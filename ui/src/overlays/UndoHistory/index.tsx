import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../api/client";
import type { ActionEntry } from "../../api/types";
import { useStudio } from "../../store";
import { GLOBAL, useShortcuts } from "../../shortcuts";
import { describe, type Context } from "../../panels/ActionLog/describe";
import { historyRows, undoStack, type HistoryRow, type Step } from "./history";
import "./undohistory.css";
import { Icon } from "../../components/Icon";

/** Enough of the log to cover the session's 500-step history in most sessions. */
const LIMIT = 2000;

const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });

function stepText(step: Step, ctx: Context): string {
  const first = describe(step.entries[0], ctx);
  return step.entries.length > 1 ? `${first} + ${step.entries.length - 1} more` : first;
}

/**
 * The undo history (Ctrl+Alt+Z): every step the session can undo or redo, newest on top, the
 * loaded project at the bottom. Clicking a row undoes or redoes until the session is there.
 */
export function UndoHistory() {
  const [open, setOpen] = useState(false);
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const [entries, setEntries] = useState<ActionEntry[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [cursor, setCursor] = useState(0);
  const list = useRef<HTMLDivElement>(null);

  useShortcuts(GLOBAL, [{ keys: "Ctrl+Alt+Z", label: "Undo history", group: "Edit", run: () => setOpen((o) => !o) }]);

  // Refetch on open and after every project change while open.
  const revision = project?.revision;
  useEffect(() => {
    if (!open) return;
    let live = true;
    const t = setTimeout(() => {
      api
        .actions(LIMIT)
        .then((e) => {
          if (!live) return;
          setEntries(Array.isArray(e) ? e : []);
          setFailed(false);
        })
        .catch(() => live && setFailed(true));
    }, 60);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [open, revision]);

  const stack = useMemo(() => undoStack(entries ?? []), [entries]);
  const rows = useMemo(() => historyRows(stack), [stack]);
  const ctx: Context = { project, devices };
  const currentIndex = rows.findIndex((r) => r.state === "current");

  // The keyboard cursor starts on the current state.
  useEffect(() => {
    if (open) setCursor(Math.max(0, currentIndex));
  }, [open, currentIndex]);
  useEffect(() => {
    list.current?.querySelector(".uh-row.is-cursor")?.scrollIntoView({ block: "nearest" });
  }, [cursor, open]);

  if (!open) return null;

  const close = () => setOpen(false);
  const jump = async (row: HistoryRow) => {
    if (busy) return;
    const n = row.position - stack.position;
    if (n === 0) return;
    setBusy(true);
    const st = useStudio.getState();
    try {
      for (let i = 0; i < Math.abs(n); i++) await (n < 0 ? st.undo() : st.redo());
    } finally {
      setBusy(false);
    }
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") close();
    else if (e.key === "ArrowDown") setCursor((c) => Math.min(rows.length - 1, c + 1));
    else if (e.key === "ArrowUp") setCursor((c) => Math.max(0, c - 1));
    else if (e.key === "Enter" && rows[cursor]) void jump(rows[cursor]);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const loading = entries === null && !failed;
  const steps = stack.done.length + stack.undone.length;

  return (
    <div className="overlay uh-overlay" onPointerDown={close}>
      <div className="uh-sheet" role="dialog" aria-label="Undo history" tabIndex={-1} onKeyDown={onKey} onPointerDown={(e) => e.stopPropagation()} ref={(el) => el?.focus({ preventScroll: true })}>
        <div className="uh-head">
          <span className="uh-title">Undo history</span>
          <span className="uh-count">
            {stack.position}/{steps}
            {busy ? " · working…" : ""}
          </span>
          <button className="icon-btn" title="Close (Esc)" aria-label="Close" onClick={close}>
            <Icon name="close" size={12} />
          </button>
        </div>
        <div className="uh-list" ref={list}>
          {failed && <div className="uh-note">Could not read the action log.</div>}
          {loading && <div className="uh-note">Loading…</div>}
          {!loading &&
            rows.map((r, i) => {
              const base = r.step === null;
              const e = r.step?.entries[0];
              const cls = ["uh-row", `is-${r.state}`, base ? "is-base" : "", i === cursor ? "is-cursor" : ""].filter(Boolean).join(" ");
              return (
                <div
                  key={base ? "base" : e!.seq}
                  className={cls}
                  title={base ? undefined : r.step!.entries.map((x) => describe(x, ctx)).join("\n")}
                  onPointerEnter={() => setCursor(i)}
                  onClick={() => void jump(r)}
                >
                  <span className="uh-mark">{r.state === "current" ? "▶" : ""}</span>
                  <span className="uh-text">{base ? (stack.fromLoad ? "Original project" : "Earlier history (not in the log)") : stepText(r.step!, ctx)}</span>
                  {e && <span className={`uh-actor is-${e.actor.kind}`}>{e.actor.kind === "agent" ? e.actor.name : e.source}</span>}
                  {e && <span className="uh-time">{clock(e.at_ms)}</span>}
                </div>
              );
            })}
        </div>
        <div className="uh-foot">↑↓ move · Enter or click to jump there · Esc close</div>
      </div>
    </div>
  );
}
