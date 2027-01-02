import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../api/client";
import type { ActionEntry } from "../../api/types";
import { useStudio } from "../../store";
import { toast } from "../../overlays/toasts";
import { runShortcut } from "../../shortcuts";
import { namesIn, otherSong } from "../ActionLog/names";
import { relTime } from "../ActionLog/nav";
import { itemLines, pendingTurn, plural, review, turns, verdictDetail, type Review, type Turn } from "./turns";
import "./agent.css";
import { clock, stamp } from "../../lib/when";

const LIMIT = 400;
const POLL_MS = 2500;
/** An agent that acted this recently is shown as working. */
const LIVE_MS = 20_000;
/** Turns and lines per turn shown before "more". */
const TURNS_SHOWN = 30;
const ITEMS_SHOWN = 6;
/** One line more than that is shown: “+1 more” would take its place without saying anything. */
const folds = (lines: number) => lines > ITEMS_SHOWN + 1;

const REVIEWED_KEY = "nervess.agent.reviewed";
function savedReviewed(): number {
  try {
    return Number(localStorage.getItem(REVIEWED_KEY)) || 0;
  } catch {
    return 0;
  }
}

const STATE_LABEL: Record<Review["state"], string> = {
  pending: "proposed",
  accepted: "accepted",
  blocked: "applied",
  undone: "undone",
  earlier: "earlier",
  none: "no edits",
};

/** What the connected agent is doing, live, with its latest edits to accept or reject. */
export function AgentPanel() {
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const open = useStudio((s) => s.ui.agentOpen);
  const setUi = useStudio((s) => s.setUi);
  const [entries, setEntries] = useState<ActionEntry[]>([]);
  const [read, setRead] = useState(false);
  const [failed, setFailed] = useState(false);
  const [reviewed, setReviewedState] = useState(savedReviewed);
  const [busy, setBusy] = useState(false);
  const [expanded, setExpanded] = useState<Set<number>>(() => new Set());
  const [now, setNow] = useState(() => Date.now());
  const inflight = useRef(false);

  const setReviewed = (seq: number) => {
    setReviewedState(seq);
    try {
      localStorage.setItem(REVIEWED_KEY, String(seq));
    } catch {
      // storage unavailable: the verdict lasts until reload
    }
  };

  const refresh = useRef(() => {});
  refresh.current = () => {
    if (inflight.current) return;
    inflight.current = true;
    api
      .actions(LIMIT)
      .then((e) => {
        setEntries(Array.isArray(e) ? e : []);
        setRead(true);
        setFailed(false);
      })
      .catch(() => setFailed(true))
      .finally(() => {
        inflight.current = false;
        setNow(Date.now());
      });
  };

  // Every edit changes the revision: refetch right after one, and poll for the agent's events.
  const revision = project?.revision;
  // Folded, it still polls (slower), so the title's live dot and proposal badge stay true.
  useEffect(() => {
    const t = setTimeout(() => refresh.current(), 120);
    return () => clearTimeout(t);
  }, [revision]);
  useEffect(() => {
    refresh.current();
    const t = setInterval(
      () => {
        if (document.visibilityState !== "hidden") refresh.current();
      },
      open ? POLL_MS : POLL_MS * 3,
    );
    return () => clearInterval(t);
  }, [open]);

  const names = useMemo(() => namesIn(entries), [entries]);
  const ctx = { project, devices, names };
  const list = useMemo(() => turns(entries, ctx), [entries, names, project, devices]);
  const reviews = useMemo(() => review(entries, list, reviewed), [entries, list, reviewed]);
  const pending = pendingTurn(list, reviews);
  const latest = list[0];
  const live = latest && now - latest.lastMs < LIVE_MS;

  const accept = (t: Turn) => {
    const r = reviews.get(t.id);
    if (!r || r.state !== "pending") return;
    setReviewed(Math.max(reviewed, r.lastSeq));
    api.event("agent_accepted", verdictDetail(t, r)).catch(() => {});
    refresh.current();
  };

  /** Undoes exactly the proposal's steps, after checking the log still says they are on top. */
  const reject = async (t: Turn) => {
    if (busy) return;
    setBusy(true);
    try {
      const fresh = await api.actions(LIMIT);
      const latestTurns = turns(fresh, ctx);
      const turn = latestTurns.find((x) => x.id === t.id);
      const r = turn && review(fresh, latestTurns, reviewed).get(t.id);
      if (!turn || !r || r.state !== "pending") {
        toast(r?.reason ?? "That proposal is no longer on top of the undo stack", "info");
        setEntries(fresh);
        return;
      }
      let undone = 0;
      for (; undone < r.steps; undone++) {
        const res = await api.undo();
        if (!res?.undone) break;
      }
      const detail = { ...verdictDetail(turn, r), undone };
      await api.event("agent_rejected", detail).catch(() => {});
      toast(`Rejected ${turn.agent}'s ${plural(r.edits, "edit")}`, "info");
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
    } finally {
      setBusy(false);
      refresh.current();
    }
  };

  const toggleItems = (id: number) => {
    const next = new Set(expanded);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setExpanded(next);
  };

  return (
    <div className={`panel agent${open ? "" : " is-closed"}`} data-scope="agent">
      <button
        type="button"
        className="panel-title agent-title"
        aria-expanded={open}
        title={`${open ? "Hide" : "Show"} the agent panel (Alt+5)`}
        onClick={() => setUi({ agentOpen: !open })}
      >
        <span className={`agent-dot${live ? " is-live" : ""}`} aria-hidden />
        <span>Agent</span>
        {latest && <span className="agent-who">{live ? `${latest.agent} working…` : latest.agent}</span>}
        {/* Open, the proposal itself is right below. */}
        {pending && !open && (
          <span className="agent-badge" title="Edits waiting for your verdict">
            1 proposal
          </span>
        )}
      </button>
      {open && (
        <>
          {pending && (
            <Proposal
              turn={pending}
              review={reviews.get(pending.id)!}
              now={now}
              busy={busy}
              onAccept={() => accept(pending)}
              onReject={() => void reject(pending)}
            />
          )}
          <div className="agent-feed" role="log" aria-live="polite" aria-label="What the agent did, newest first">
            {failed && entries.length === 0 && <div className="muted">The action log is not reachable.</div>}
            {!failed && !read && <div className="muted">Reading the log…</div>}
            {!failed && read && list.length === 0 && (
              <div className="muted">
                No agent has acted yet.
                <button type="button" className="agent-connect" title="How to connect Claude Code or another agent to this project (Ctrl+Alt+A)" onClick={() => void runShortcut("Connect an agent…")}>
                  Connect an agent…
                </button>
              </div>
            )}
            {list.slice(0, TURNS_SHOWN).map((t) => {
              const r = reviews.get(t.id)!;
              const all = expanded.has(t.id);
              const elsewhere = otherSong(names, t.id);
              const lines = itemLines(t, ctx);
              const items = all || !folds(lines.length) ? lines : lines.slice(0, ITEMS_SHOWN);
              return (
                <section key={t.id} className={`agent-turn is-${r.state}`} aria-label={`${t.agent}, ${plural(t.edits, "edit")}`}>
                  <header className="agent-turn-head" title={`${stamp(t.firstMs)} → ${clock(t.lastMs, true)} · via ${t.source}`}>
                    <span className="agent-name">{t.agent}</span>
                    <span className="agent-time">{relTime(t.lastMs, now)}</span>
                    <span className="agent-sum">
                      {t.edits ? t.applied === t.edits ? plural(t.edits, "edit") : `${t.applied} of ${t.edits} left` : plural(t.items.length, "action")}
                    </span>
                    <span
                      className={`agent-state is-${r.state}`}
                      title={elsewhere ? `Made in ${elsewhere === "another song" ? elsewhere : `another song, “${elsewhere}”`}: this song does not have these edits` : r.reason}
                    >
                      {elsewhere ? `in ${elsewhere}` : STATE_LABEL[r.state]}
                    </span>
                    {t.edits > 0 && r.state !== "pending" && r.state !== "undone" && r.state !== "earlier" && (
                      <button type="button" className="agent-btn" disabled title={r.reason} aria-label={`Reject: ${r.reason}`}>
                        Reject
                      </button>
                    )}
                  </header>
                  <ul className="agent-items">
                    {items.map((it) => (
                      <li
                        key={it.entry.seq}
                        className={`agent-item is-${it.entry.action}${it.applied === false ? " is-off" : ""}`}
                        title={`${it.line}\n#${it.entry.seq} · ${clock(it.entry.at_ms, true)} · ${it.tool} via ${it.entry.source}${it.entry.error ? `\n${it.entry.error}` : ""}${it.applied === false ? "\nNo longer applied (undone)" : it.applied ? "\nApplied" : ""}`}
                      >
                        <span className={`agent-mark${it.applied ? " is-on" : ""}`} aria-label={it.applied ? "applied" : it.applied === false ? "undone" : undefined}>
                          {it.applied === null ? "·" : it.applied ? "●" : "○"}
                        </span>
                        <span className="agent-line">{it.line}</span>
                      </li>
                    ))}
                  </ul>
                  {folds(lines.length) && (
                    <button type="button" className="agent-more" onClick={() => toggleItems(t.id)}>
                      {all ? "less" : `+${lines.length - ITEMS_SHOWN} more`}
                    </button>
                  )}
                </section>
              );
            })}
          </div>
        </>
      )}
    </div>
  );
}

interface ProposalProps {
  turn: Turn;
  review: Review;
  now: number;
  busy: boolean;
  onAccept: () => void;
  onReject: () => void;
}

/** The pending proposal: the agent's newest edits on top of the undo stack. */
function Proposal({ turn, review: r, now, busy, onAccept, onReject }: ProposalProps) {
  return (
    <div className="agent-proposal" role="region" aria-label="Pending proposal">
      <div className="agent-proposal-text">
        <b>{turn.agent}</b> proposes {plural(r.edits, "edit")}
        {r.steps !== r.edits && <span className="agent-sub"> in {plural(r.steps, "step")}</span>}
        <span className="agent-sub"> · {relTime(turn.lastMs, now)}</span>
      </div>
      <div className="agent-proposal-btns">
        <button type="button" className="agent-btn is-accept" disabled={busy} title="Keep these edits and mark them reviewed" onClick={onAccept}>
          Accept
        </button>
        <button type="button" className="agent-btn is-reject" disabled={busy} title={r.reason} onClick={onReject}>
          {busy ? "Rejecting…" : "Reject"}
        </button>
      </div>
    </div>
  );
}
