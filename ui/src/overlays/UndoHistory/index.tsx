import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../api/client";
import type { History } from "../../api/types";
import { useStudio } from "../../store";
import { GLOBAL, useShortcuts } from "../../shortcuts";
import { bindKeys, UNDO_HISTORY_KEYS } from "../../shortcuts/keymap";
import { describe, describeMany, manyKey, type Context } from "../../panels/ActionLog/describe";
import { fromHistory, historyRows, type HistoryRow, type Step } from "./history";
import "./undohistory.css";
import { DialogClose } from "../../components";
import { clock } from "../../lib/when";
import { Loading } from "../../components/Loading";


function StepText({ step, ctx }: { step: Step; ctx: Context }) {
  const count = step.count ?? step.entries.length;
  const first = step.entries[0] && describe(step.entries[0], ctx);
  // One action on many notes, clips or tracks reads as one, as in the action log.
  const key = manyKey(step.entries[0]?.command);
  const commands = step.entries.flatMap((e) => (e.command && manyKey(e.command) === key ? [e.command] : []));
  const same = key !== null && count > 1 && commands.length === count;
  const what = same ? describeMany(commands, ctx) : first && count > 1 ? `${first} + ${count - 1} more` : first;
  if (!step.named) return <>{what ?? step.label ?? ""}</>;
  // A named step says what it did too: "Create track" alone does not tell two of them apart.
  return (
    <>
      {step.label}
      {what && <span className="uh-what"> · {what}</span>}
    </>
  );
}

/**
 * The undo history (Ctrl+Alt+Z): every step the session can undo or redo, newest on top, the
 * loaded project at the bottom. Clicking a row undoes or redoes until the session is there.
 */
export function UndoHistory() {
  const [open, setOpen] = useState(false);
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const [history, setHistory] = useState<History | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [cursor, setCursor] = useState(0);
  const list = useRef<HTMLDivElement>(null);

  useShortcuts(GLOBAL, bindKeys(UNDO_HISTORY_KEYS, { "Undo history": () => setOpen((o) => !o) }));

  // Refetch on open and after every project change while open.
  const revision = project?.revision;
  useEffect(() => {
    if (!open) return;
    let live = true;
    const t = setTimeout(() => {
      api
        .history()
        .then((h) => {
          if (!live) return;
          setHistory(h);
          setFailed(false);
        })
        .catch(() => live && setFailed(true));
    }, 60);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [open, revision]);

  const stack = useMemo(() => fromHistory(history ?? { position: 0, steps: [], truncated: false, revision: 0 }), [history]);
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
    try {
      // One request, however far: the session undoes or redoes every step on the way.
      setHistory(await api.historyJump(row.position));
    } catch {
      setFailed(true);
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

  const loading = history === null && !failed;
  const steps = stack.done.length + stack.undone.length;

  return (
    <div className="overlay uh-overlay" onPointerDown={close}>
      <div className="uh-sheet" role="dialog" aria-label="Undo history" tabIndex={-1} onKeyDown={onKey} onPointerDown={(e) => e.stopPropagation()} ref={(el) => el?.focus({ preventScroll: true })}>
        <div className="uh-head">
          <span className="uh-title">Undo history</span>
          <span className="uh-count">
            {failed || loading ? "" : `${stack.position}/${steps}`}
            {busy ? " · working…" : ""}
          </span>
          <DialogClose onClose={close} />
        </div>
        <div className="uh-list" ref={list}>
          {failed && <div className="uh-note is-error">Could not read the undo history.</div>}
          {loading && <Loading className="uh-note" />}
          {!loading &&
            !failed &&
            rows.map((r, i) => {
              const base = r.step === null;
              const e = r.step?.entries[0];
              const cls = ["uh-row", `is-${r.state}`, base ? "is-base" : "", i === cursor ? "is-cursor" : ""].filter(Boolean).join(" ");
              return (
                <div
                  key={r.position}
                  className={cls}
                  title={base ? undefined : r.step!.entries.map((x) => describe(x, ctx)).join("\n")}
                  onPointerEnter={() => setCursor(i)}
                  onClick={() => void jump(r)}
                >
                  <span className="uh-mark">{r.state === "current" ? "▶" : ""}</span>
                  <span className="uh-text">{base ? (stack.fromLoad ? "Original project" : "Earlier history (past the undo limit)") : <StepText step={r.step!} ctx={ctx} />}</span>
                  {e && <span className={`uh-actor is-${e.actor.kind}`}>{e.actor.kind === "human" ? "you" : e.actor.name}</span>}
                  {e && <span className="uh-time">{clock(e.at_ms, true)}</span>}
                </div>
              );
            })}
        </div>
        <div className="uh-foot">↑↓ move · Enter or click to jump there · Esc close</div>
      </div>
    </div>
  );
}
