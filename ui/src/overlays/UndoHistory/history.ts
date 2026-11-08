// The session's linear undo stack, rebuilt from the action log the way studio-log's replay does:
// commands push a step (and clear the redo stack), an undo moves the top step to the redo stack,
// a redo moves it back. Loading a project (`project_loaded`, `session_start`) clears both, as
// `Session::load` does.

import type { ActionEntry, History } from "../../api/types";

/** Events after which the session's history starts afresh. */
export const RESET_EVENTS = ["session_start", "project_loaded"];
/**
 * Privacy events: logging was paused or a span forgotten, so edits the session can still undo
 * may be missing from the log. History restarts there, and the base is not the loaded project.
 */
export const GAP_EVENTS = ["logging_resumed", "log_forgotten"];

/** As `Session`'s own limit: older steps fall off the bottom. */
export const HISTORY_LIMIT = 500;

/**
 * One undo step: a single command, or every command of one batch or gesture (each command after
 * the first says it `joins`; in older logs that did not say, consecutive commands by the same
 * actor and source in the same millisecond, as studio-log's replay groups them).
 */
export interface Step {
  entries: ActionEntry[];
  /** From the session's own history: its label, whether it was given, how many commands. */
  label?: string;
  named?: boolean;
  count?: number;
}

export interface UndoStack {
  /** Applied steps, oldest first; the last one is the current state. */
  done: Step[];
  /** Undone steps in redo order reversed: the last one is the next redo. */
  undone: Step[];
  /** How many steps are applied (`done.length`); 0 is the base state. */
  position: number;
  /**
   * Whether the base under `done` is the project as loaded. False when the entries start after
   * the load, a privacy gap restarted the history, or older steps fell off the limit.
   */
  fromLoad: boolean;
}

/** Whether command `b` joins the undo step of command `a`, logged right before it. */
export const sameStep = (a: ActionEntry, b: ActionEntry) =>
  b.joins !== undefined
    ? b.joins
    : a.at_ms === b.at_ms && a.source === b.source && a.actor.kind === b.actor.kind && a.actor.name === b.actor.name;

/** Replays `entries` (any order; sorted by seq) into the undo stack they leave. */
export function undoStack(entries: readonly ActionEntry[]): UndoStack {
  const sorted = [...entries].sort((a, b) => a.seq - b.seq);
  let done: Step[] = [];
  let undone: Step[] = [];
  let fromLoad = false;
  // The step the next command may join (a batch still being read).
  let open: Step | null = null;
  for (const e of sorted) {
    if (e.action === "command") {
      const last = open?.entries[open.entries.length - 1];
      if (open && last && sameStep(last, e)) {
        open.entries.push(e);
        continue;
      }
      open = { entries: [e] };
      done.push(open);
      if (done.length > HISTORY_LIMIT) {
        done = done.slice(done.length - HISTORY_LIMIT);
        fromLoad = false;
      }
      undone = [];
      continue;
    }
    open = null;
    if (e.action === "undo") {
      const s = done.pop();
      if (s) undone.push(s);
    } else if (e.action === "redo") {
      const s = undone.pop();
      if (s) done.push(s);
    } else if (e.action === "event") {
      const what = e.what ?? "";
      if (RESET_EVENTS.includes(what) || GAP_EVENTS.includes(what)) {
        done = [];
        undone = [];
        fromLoad = RESET_EVENTS.includes(what);
      }
    }
  }
  return { done, undone, position: done.length, fromLoad };
}

/** One line of the history list, top (furthest redo) to bottom (the base state). */
export interface HistoryRow {
  /** The position the session is at after this row's step; 0 is the base. */
  position: number;
  step: Step | null;
  state: "undone" | "current" | "done" | "base";
}

export function historyRows(s: UndoStack): HistoryRow[] {
  const rows: HistoryRow[] = [];
  s.undone.forEach((step, j) => rows.push({ position: s.position + s.undone.length - j, step, state: "undone" }));
  for (let i = s.done.length - 1; i >= 0; i--) {
    rows.push({ position: i + 1, step: s.done[i], state: i === s.done.length - 1 ? "current" : "done" });
  }
  rows.push({ position: 0, step: null, state: s.position === 0 ? "current" : "base" });
  return rows;
}


/**
 * The session's own undo history (`GET /api/history`) as an undo stack: exact, labelled, and
 * independent of the action log (which may be paused). Each step's commands become entries so
 * the list describes them as the action log does.
 */
export function fromHistory(h: History): UndoStack {
  const steps: Step[] = h.steps.map((s, i) => ({
    label: s.label,
    named: s.named,
    count: s.count,
    entries: s.commands.map((command, j) => ({
      seq: i * 1000 + j + 1,
      at_ms: s.at_ms,
      actor: s.actor,
      source: s.source,
      action: "command" as const,
      command,
      project: "",
      tempo_bpm: 0,
    })),
  }));
  const done = steps.slice(0, h.position);
  const undone = steps.slice(h.position).reverse();
  return { done, undone, position: h.position, fromLoad: !h.truncated };
}
