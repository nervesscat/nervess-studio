// The agent panel's pure logic: the action log's agent entries grouped into turns, and which
// turn is the pending proposal the human can accept or reject (undo).

import type { ActionEntry } from "../../api/types";
import { GAP_EVENTS, RESET_EVENTS, undoStack } from "../../overlays/UndoHistory/history";
import { describe, describeAction, oneAction, type Context } from "../ActionLog/describe";

/** A quiet spell this long ends an agent's turn even when nobody else acted in between. */
export const TURN_GAP_MS = 3 * 60_000;

export interface Item {
  entry: ActionEntry;
  /** One line in words (the action log's own description). */
  line: string;
  /** The command type, event name or "undo"/"redo": what the agent asked the studio for. */
  tool: string;
  /** For an edit: whether it is applied now (on the undo stack). null for anything else. */
  applied: boolean | null;
}

export interface Turn {
  /** The seq of its oldest entry: stable while the turn grows. */
  id: number;
  agent: string;
  /** How the agent reached the studio ("mcp", "api"...), from its newest entry. */
  source: ActionEntry["source"];
  /** Newest first. */
  items: Item[];
  firstMs: number;
  lastMs: number;
  /** The seq of its newest entry. */
  lastSeq: number;
  /** Edits it made (commands the studio ran). */
  edits: number;
  /** Of those, how many are applied now. */
  applied: number;
  /** The song file it worked on (null: one not saved yet); undefined when the log read in does not say. */
  song: string | null | undefined;
}

/** What the studio was asked for, in its own vocabulary. */
export function toolOf(e: ActionEntry): string {
  switch (e.action) {
    case "command":
    case "rejected":
      return e.command?.type ?? e.action;
    case "event":
      return e.what ?? "event";
    default:
      return e.action;
  }
}

/**
 * Whether a human entry ends the agent's turn: anything that changes the project or its history
 * does; listening (play, stop, seek, audition...) does not.
 */
function breaksTurn(e: ActionEntry): boolean {
  if (e.action !== "event") return true;
  const what = e.what ?? "";
  return RESET_EVENTS.includes(what) || GAP_EVENTS.includes(what);
}

/** Agent entries grouped into turns (consecutive actions of one agent), newest turn first. */
export function turns(entries: readonly ActionEntry[], ctx: Context, gapMs = TURN_GAP_MS): Turn[] {
  const sorted = [...entries].sort((a, b) => a.seq - b.seq);
  const applied = appliedSeqs(sorted);
  const out: Turn[] = [];
  let open: Turn | null = null;
  let song: string | null | undefined;
  for (const e of sorted) {
    if (e.action === "event" && NAMES_SONG.has(e.what ?? "")) song = (e.detail as { path?: string | null } | null)?.path ?? null;
    if (e.actor.kind !== "agent") {
      if (breaksTurn(e)) open = null;
      continue;
    }
    if (!open || open.agent !== e.actor.name || e.at_ms - open.lastMs > gapMs) {
      open = { id: e.seq, agent: e.actor.name, source: e.source, items: [], firstMs: e.at_ms, lastMs: e.at_ms, lastSeq: e.seq, edits: 0, applied: 0, song };
      out.push(open);
    }
    const isEdit = e.action === "command";
    const on = isEdit ? applied.has(e.seq) : null;
    open.items.unshift({ entry: e, line: describe(e, ctx), tool: toolOf(e), applied: on });
    open.lastMs = e.at_ms;
    open.lastSeq = e.seq;
    open.source = e.source;
    if (isEdit) open.edits++;
    if (on) open.applied++;
  }
  return out.reverse();
}

/** A turn's items as the panel lists them: what one step did to many notes, clips or tracks is one line. */
export function itemLines(t: Pick<Turn, "items">, ctx: Context): (Item & { entries: ActionEntry[] })[] {
  const oldest = [...t.items].reverse();
  const entries = oldest.map((i) => i.entry);
  const out: (Item & { entries: ActionEntry[] })[] = [];
  for (let i = entries.length - 1; i >= 0; i--) {
    const step = oneAction(entries, i);
    out.push({ ...oldest[i], line: step.length > 1 ? describeAction(step, ctx) : oldest[i].line, entries: step });
    i -= step.length - 1;
  }
  return out;
}

/** Events that say which song file is open from there on. */
const NAMES_SONG = new Set([...RESET_EVENTS, "project_saved"]);

/** Whose turn it was, when that is not the song open now: its file's name, or null. */
export function otherSong(t: Pick<Turn, "song">, open: string | null | undefined): string | null {
  if (t.song === undefined || (t.song ?? null) === (open ?? null)) return null;
  return t.song === null ? "a song not saved" : t.song.split(/[\\/]/).pop()!.replace(/\.nervess$/i, "");
}

const isReset = (e: ActionEntry) => e.action === "event" && RESET_EVENTS.includes(e.what ?? "");

/**
 * The edits that were applied last time anyone could undo them: opening a song starts the undo
 * history afresh, which does not take back what was in place when it was saved or closed.
 * `entries` oldest first.
 */
function appliedSeqs(entries: readonly ActionEntry[]): Set<number> {
  const s = new Set<number>();
  const keep = (part: readonly ActionEntry[]) => {
    for (const step of undoStack(part).done) for (const e of step.entries) s.add(e.seq);
  };
  let from = 0;
  entries.forEach((e, i) => {
    if (!isReset(e)) return;
    keep(entries.slice(from, i));
    from = i;
  });
  keep(entries.slice(from));
  return s;
}

/**
 * Where a turn stands with the human:
 * - `pending`: its newest edits are on top of the undo stack and not yet accepted: the proposal.
 * - `accepted`: on top of the stack, and the human accepted all of it.
 * - `blocked`: some of it is applied, but someone else's edits sit on top of it.
 * - `undone`: it made edits, none of which is applied any more.
 * - `earlier`: it kept edits, made before the song was last opened: undo no longer reaches them.
 * - `none`: it made no edits (it only listened, analysed or rendered).
 */
export type TurnState = "pending" | "accepted" | "blocked" | "undone" | "earlier" | "none";

export interface Review {
  state: TurnState;
  /** Undo steps a reject takes back (pending only). */
  steps: number;
  /** Edits in those steps. */
  edits: number;
  /** The newest seq a reject or accept covers. */
  lastSeq: number;
  /** Why reject is off (or what it does), for a tooltip. */
  reason: string;
}

/**
 * Each turn's review state, keyed by turn id. `reviewed` is the newest seq the human has
 * accepted: edits up to it are kept and never part of a proposal again.
 */
export function review(entries: readonly ActionEntry[], list: readonly Turn[], reviewed: number): Map<number, Review> {
  const stack = undoStack(entries);
  const turnOf = new Map<number, number>();
  for (const t of list) for (const it of t.items) turnOf.set(it.entry.seq, t.id);
  /** Step index → the turn it belongs to, or "human" / "other". */
  const ownerOf = (i: number): number | "human" | "other" => {
    const e = stack.done[i].entries[0];
    if (e.actor.kind === "human") return "human";
    return turnOf.get(e.seq) ?? "other";
  };
  const out = new Map<number, Review>();
  for (const t of list) {
    const base = { steps: 0, edits: 0, lastSeq: t.lastSeq };
    if (t.edits === 0) {
      out.set(t.id, { ...base, state: "none", reason: "This turn made no edits" });
      continue;
    }
    let lo = -1;
    stack.done.forEach((_, i) => {
      if (lo < 0 && ownerOf(i) === t.id) lo = i;
    });
    if (lo < 0 && t.applied > 0 && entries.some((e) => isReset(e) && e.seq > t.lastSeq)) {
      out.set(t.id, { ...base, state: "earlier", reason: "Made before the song was last opened: undo does not go back that far" });
      continue;
    }
    if (lo < 0) {
      out.set(t.id, { ...base, state: "undone", reason: "None of this turn's edits is applied any more" });
      continue;
    }
    let reason = "";
    for (let i = lo; i < stack.done.length && !reason; i++) {
      const o = ownerOf(i);
      if (o === "human") reason = "You edited after this turn: rejecting it would undo your edits too (the action log can undo back to it)";
      else if (o !== t.id) reason = "A newer agent turn is on top of the undo stack: reject or accept that one first";
    }
    if (reason) {
      out.set(t.id, { ...base, state: "blocked", reason });
      continue;
    }
    // On top of the stack: the steps after what the human already accepted are the proposal.
    let steps = 0;
    let edits = 0;
    for (let i = stack.done.length - 1; i >= lo; i--) {
      const step = stack.done[i].entries;
      if (Math.max(...step.map((e) => e.seq)) <= reviewed) break;
      steps++;
      edits += step.length;
    }
    out.set(
      t.id,
      steps
        ? { ...base, state: "pending", steps, edits, reason: `Undo ${plural(steps, "step")} (${plural(edits, "edit")}) this agent just made` }
        : { ...base, state: "accepted", reason: "You accepted these edits" },
    );
  }
  return out;
}

/** The turn waiting for the human's verdict, if any (there is at most one). */
export function pendingTurn(list: readonly Turn[], reviews: ReadonlyMap<number, Review>): Turn | undefined {
  return list.find((t) => reviews.get(t.id)?.state === "pending");
}

/** The detail of an `agent_accepted` / `agent_rejected` event: what the verdict covered. */
export function verdictDetail(t: Turn, r: Review): Record<string, unknown> {
  const applied = t.items.filter((i) => i.applied);
  const covered = applied.slice(0, r.edits || applied.length);
  return {
    agent: t.agent,
    turn: t.id,
    steps: r.steps,
    edits: covered.length,
    first_seq: covered.length ? covered[covered.length - 1].entry.seq : t.id,
    last_seq: r.lastSeq,
    commands: [...new Set(covered.map((i) => i.tool))],
  };
}

export const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
