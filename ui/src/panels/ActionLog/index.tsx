import { type KeyboardEvent, type ReactNode, type RefObject, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { useKept } from "../../lib/useKept";
import { api } from "../../api/client";
import type { ActionEntry, ForgetPreview, ForgetRange } from "../../api/types";
import { Select } from "../../components";
import { useVirtualRows } from "../../components/useVirtualRows";
import { useStudio } from "../../store";
import { TasteView } from "./TasteView";
import { agentNames, describe, describeStep, rows, stats, targetOf, toJsonl, type Context, type Filter, type Kind, type Row } from "./describe";
import { dropKeptTaste } from "./keptTaste";
import { elsewhere, namesIn } from "./names";
import { moveCursor, relTime, undoIndex, undosBefore } from "./nav";
import { shownEntries, toJson } from "./search";
import { FORGET_PRESETS, forgetQuestion, forgetRange, type ForgetPreset } from "./privacy";
import "./actionlog.css";
import { tip, useShortcutTips } from "../../shortcuts/tip";
import { Icon } from "../../components/Icon";
import { undoText } from "../../lib/undoLabel";
import { clock, stamp } from "../../lib/when";

const LIMIT = 400;
const POLL_MS = 4000;
/** One row's height in px (see `.alog-row` in actionlog.css): the list is windowed by it. */
const ROW_H = 19;

const KINDS: { kind: Kind; label: string; title: string }[] = [
  { kind: "edit", label: "Edits", title: "Commands that changed the project" },
  { kind: "history", label: "Undo", title: "Undo and redo" },
  {
    kind: "event",
    label: "Events",
    title: "Play, audition, preset browsing… (taste signals)",
  },
  { kind: "rejected", label: "Rejected", title: "Commands the studio refused" },
];

type View = "log" | "taste";
const REL_KEY = "nervess.alog.relative";
function savedRelative(): boolean {
  try {
    return localStorage.getItem(REL_KEY) === "1";
  } catch {
    return false;
  }
}
const VIEW_KEY = "nervess.alog.view";
function savedView(): View {
  try {
    return localStorage.getItem(VIEW_KEY) === "taste" ? "taste" : "log";
  } catch {
    return "log";
  }
}

const time = (ms: number) => {
  const d = new Date(ms);
  const t = clock(ms, true);
  return d.toDateString() === new Date().toDateString() ? t : `${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${t}`;
};

/** Saves text as a file through a temporary link. */
/** A row's tooltip: its line, and each thing it was done to when one step did it to several. */
function inWords(r: Row, ctx: Context): string {
  if (r.entries.length === r.count) return r.line;
  const each = r.entries.slice(0, 12).map((e) => describe(e, ctx));
  return [`${r.line}:`, ...each.reverse(), ...(r.entries.length > each.length ? ["…"] : [])].join("\n");
}

function download(name: string, text: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** The "Forget…" bar's state: the chosen span, then the server's preview of it. */
interface Forgetting {
  preset: ForgetPreset;
  range: ForgetRange | null;
  preview?: ForgetPreview;
  busy?: boolean;
  error?: string;
}

/**
 * The rows in view of the scrolling list `box`: only those are rendered, with spacers for the
 * rest. Mounted inside the list, so a remount (the list comes back after the Taste view) rebinds.
 */
function AlogWindow({ box, count, children }: { box: RefObject<HTMLDivElement | null>; count: number; children: (start: number, end: number) => ReactNode }) {
  const w = useVirtualRows(box, count, ROW_H);
  return (
    <>
      <div style={{ height: w.before }} aria-hidden />
      {children(w.start, w.end)}
      <div style={{ height: w.after }} aria-hidden />
    </>
  );
}

/** The live action log: who did what, newest first, filterable by actor, kind and text. */
export function ActionLog() {
  useShortcutTips();
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const select = useStudio((s) => s.select);
  const undo = useStudio((s) => s.undo);
  const redo = useStudio((s) => s.redo);
  const [entries, setEntries] = useState<ActionEntry[]>([]);
  /** The studio has answered once: an empty list is empty, not on its way. */
  const [read, setRead] = useState(false);
  const [failed, setFailed] = useState(false);
  const [actor, setActor] = useKept("log.actor", "all");
  const [kinds, setKinds] = useKept<Set<Kind>>("log.kinds", new Set(["edit", "history", "event", "rejected"]));
  const [text, setText] = useKept("log.text", "");
  const [view, setViewState] = useState<View>(savedView);
  const setView = (v: View) => {
    setViewState(v);
    try {
      localStorage.setItem(VIEW_KEY, v);
    } catch {
      // storage unavailable: the choice lasts until reload
    }
  };
  const [relative, setRelativeState] = useState(savedRelative);
  const setRelative = (on: boolean) => {
    setRelativeState(on);
    try {
      localStorage.setItem(REL_KEY, on ? "1" : "0");
    } catch {
      // storage unavailable: the choice lasts until reload
    }
  };
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!relative) return;
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 10_000);
    return () => clearInterval(t);
  }, [relative]);
  // The keyboard cursor, kept on the same entry (by seq) as new entries arrive on top.
  const [cursorSeq, setCursorSeq] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  /** null until the server has said (or when it has no privacy routes). */
  const [paused, setPaused] = useState<boolean | null>(null);
  const [forgetting, setForgetting] = useState<Forgetting | null>(null);
  /** Entries marked with Ctrl/Shift-click (at most two), by seq: [oldest, newest] times of the row. */
  const [marks, setMarks] = useState<Map<number, [number, number]>>(() => new Map());
  const inflight = useRef(false);
  const again = useRef(false);
  const lastKey = useRef("");
  const listRef = useRef<HTMLDivElement>(null);

  const refresh = useRef(() => {});
  refresh.current = () => {
    if (inflight.current) {
      again.current = true;
      return;
    }
    inflight.current = true;
    api
      .actions(LIMIT)
      .then((e) => {
        const next = Array.isArray(e) ? e : [];
        // Same answer, same list: no re-render.
        const key = JSON.stringify(next);
        if (key !== lastKey.current) {
          lastKey.current = key;
          setEntries(next);
        }
        setRead(true);
        setFailed(false);
      })
      .catch(() => setFailed(true))
      .finally(() => {
        inflight.current = false;
        if (again.current) {
          again.current = false;
          refresh.current();
        }
      });
  };
  const loadPrivacy = () =>
    api.log
      .privacy()
      .then((p) => setPaused(!!p.paused))
      .catch(() => {});

  // Every project change is an action: refetch shortly after one, and poll for events.
  const revision = project?.revision;
  // The Taste view has its own reads, and says in this list's words what an agent's edit did.
  useEffect(() => {
    const t = setTimeout(() => refresh.current(), 120);
    return () => clearTimeout(t);
  }, [revision, view]);
  useEffect(() => {
    void loadPrivacy();
    const t = setInterval(() => {
      if (document.visibilityState === "hidden") return;
      // An agent or another window may pause logging too.
      void loadPrivacy();
      // Events without an edit (play, audition) are for the list alone.
      if (viewRef.current === "log") refresh.current();
    }, POLL_MS);
    return () => clearInterval(t);
  }, []);
  const viewRef = useRef(view);
  viewRef.current = view;

  const togglePaused = () => {
    if (paused === null) return;
    api.log
      .setPaused(!paused)
      .then((p) => setPaused(!!p.paused))
      .catch(() => void loadPrivacy())
      .finally(() => refresh.current());
  };

  const markedTimes = [...marks.values()].flat();
  /** Picks a span and asks the server what forgetting it would delete. */
  const previewForget = (preset: ForgetPreset) => {
    const range = forgetRange(preset, Date.now(), markedTimes);
    if (!range) {
      setForgetting({ preset, range, error: "Ctrl-click one or two entries to mark the span." });
      return;
    }
    setForgetting({ preset, range, busy: true });
    api.log
      .forgetPreview(range)
      .then((preview) => setForgetting((f) => (f && f.range === range ? { preset, range, preview } : f)))
      .catch((e: Error) => setForgetting((f) => (f && f.range === range ? { preset, range, error: e.message } : f)));
  };
  const confirmForget = () => {
    const f = forgetting;
    if (!f?.range || !f.preview?.entries || f.busy) return;
    setForgetting({ ...f, busy: true });
    api.log
      .forget(f.range)
      .then(() => {
        dropKeptTaste();
        setForgetting(null);
        setMarks(new Map());
      })
      .catch((e: Error) => setForgetting({ ...f, busy: false, error: e.message }))
      .finally(() => refresh.current());
  };
  const toggleMark = (r: Row) => {
    const next = new Map(marks);
    if (next.has(r.entry.seq)) next.delete(r.entry.seq);
    else {
      if (next.size >= 2) next.delete(next.keys().next().value!);
      next.set(r.entry.seq, [r.oldest.at_ms, r.entry.at_ms]);
    }
    setMarks(next);
    if (forgetting?.preset === "marked") setForgetting(null);
  };

  // Typing stays responsive on a long log: the list catches up with the query when React is idle.
  const query = useDeferredValue(text);
  const filter: Filter = { actor, kinds, text: query };
  const names = useMemo(() => namesIn(entries), [entries]);
  /** An entry of the log in words, as the log itself puts it; null when it is not read in. */
  const lineOf = (seq: number, commands: number) => describeStep(entries, seq, commands, { project, devices, names });
  const list = useMemo(() => rows(entries, { project, devices, names }, filter), [names, entries, project, devices, actor, kinds, query]);
  const exportShown = (lines: boolean) => {
    const shown = shownEntries(list);
    const stamp = new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-");
    if (lines) download(`actions-${stamp}.jsonl`, toJsonl(shown), "application/x-ndjson");
    else download(`actions-${stamp}.json`, toJson(shown, filter), "application/json");
  };
  const agents = useMemo(() => agentNames(entries), [entries]);
  const taste = useMemo(() => stats(entries), [entries]);
  const human = taste.edits.human ?? 0;
  const agentEdits = Object.entries(taste.edits).filter(([n]) => n !== "human");

  const open = (r: Row) => {
    if (!project || elsewhere(names, r.entry.seq)) return;
    const t = targetOf(r.entry, project);
    const patch: Parameters<typeof select>[0] = {};
    if (t.track !== undefined && project.tracks.some((x) => x.id === t.track)) patch.selectedTrack = t.track;
    if (t.clip !== undefined && project.clips.some((x) => x.id === t.clip)) {
      patch.selectedClip = t.clip;
      patch.selectedClips = [t.clip];
    }
    if (t.device !== undefined) patch.selectedDevice = t.device;
    if (Object.keys(patch).length) select(patch);
  };

  const steps = useMemo(() => undoIndex(entries), [entries]);
  const cursor = cursorSeq === null ? -1 : list.findIndex((r) => r.entry.seq === cursorSeq);
  useEffect(() => {
    const el = listRef.current;
    if (cursorSeq === null || !el) return;
    const row = el.querySelector(`[data-seq="${cursorSeq}"]`);
    if (row) {
      row.scrollIntoView({ block: "nearest" });
      return;
    }
    // Not rendered (the window is only the rows in view): scroll the cursor's slot into view.
    const top = cursor * ROW_H;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + ROW_H > el.scrollTop + el.clientHeight) el.scrollTop = top + ROW_H - el.clientHeight;
  }, [cursorSeq]);

  /** Undoes this row's edits and every step applied after them, one undo at a time. */
  const undoBefore = async (r: Row) => {
    const n = undosBefore(steps, r.entries);
    if (!n || busy) return;
    setBusy(true);
    try {
      for (let i = 0; i < n; i++) {
        if (useStudio.getState().project?.can_undo === false) break;
        await undo();
      }
    } finally {
      setBusy(false);
      refresh.current();
    }
  };

  const onListKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget) return;
    const row = cursor >= 0 ? list[cursor] : undefined;
    if (e.key === "Enter" && row) {
      e.preventDefault();
      open(row);
      return;
    }
    if ((e.key === "Backspace" || e.key === "Delete") && e.shiftKey && row) {
      e.preventDefault();
      void undoBefore(row);
      return;
    }
    if (e.key === "Escape" && cursorSeq !== null) {
      e.preventDefault();
      setCursorSeq(null);
      return;
    }
    const page = Math.max(1, Math.floor((e.currentTarget.clientHeight || 150) / 19));
    const next = moveCursor(e.key, cursor, list.length, page);
    if (next === null) return;
    e.preventDefault();
    setCursorSeq(list[next].entry.seq);
  };

  return (
    <div className="panel alog">
      <div className="panel-title alog-title">
        <span className="alog-views" role="tablist" aria-label="Action log view">
          {(["log", "taste"] as const).map((v) => (
            <button
              key={v}
              type="button"
              role="tab"
              aria-selected={view === v}
              className={`alog-view${view === v ? " is-on" : ""}`}
              title={v === "log" ? "Every action, newest first" : "What you keep and undo, the devices you use, your habits"}
              onClick={() => setView(v)}
              onKeyDown={(e) => {
                if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
                e.preventDefault();
                const next = v === "log" ? "taste" : "log";
                setView(next);
                (e.currentTarget.parentElement?.querySelector(`[data-view="${next}"]`) as HTMLElement | null)?.focus();
              }}
              data-view={v}
              tabIndex={view === v ? 0 : -1}
            >
              {v === "log" ? "Action log" : "Taste"}
            </button>
          ))}
          {paused && (
            <span className="alog-paused" title="Nothing is being logged: no edits, plays or feedback">
              Paused
            </span>
          )}
        </span>
        <span className="alog-tools">
          <button
            className={`alog-logging${paused ? " is-paused" : paused === false ? " is-on" : ""}`}
            aria-pressed={paused === false}
            disabled={paused === null}
            title={
              paused === null
                ? "Logging state unknown"
                : paused
                  ? "Logging is paused: click to resume"
                  : "Logging is on: click to pause (nothing is logged while paused)"
            }
            onClick={togglePaused}
          >
            Logging {paused === null ? "?" : paused ? "off" : "on"}
          </button>
          {view === "log" && (
            <button
              className={`alog-btn${forgetting ? " is-active" : ""}`}
              title="Forget actions: delete a span of the log for good"
              onClick={() => (forgetting ? setForgetting(null) : previewForget(marks.size ? "marked" : "15m"))}
            >
              Forget…
            </button>
          )}
          <span className="alog-pair">
            <button className="alog-btn" title={tip(undoText("Undo", project?.undo_label), "Undo")} disabled={project?.can_undo === false} aria-label="Undo" onClick={() => void undo()}>
              <Icon name="undo" size={12} />
            </button>
            <button className="alog-btn" title={tip(undoText("Redo", project?.redo_label), "Redo")} disabled={project?.can_redo === false} aria-label="Redo" onClick={() => void redo()}>
              <Icon name="redo" size={12} />
            </button>
          </span>
          {view === "log" && (
            <button
              className="alog-btn"
              title="Export the shown entries as JSON (Shift-click: JSON lines)"
              aria-label="Export shown entries"
              disabled={!list.length}
              onClick={(e) => exportShown(e.shiftKey)}
            >
              <Icon name="download" size={12} />
            </button>
          )}
          {view === "log" && <span className="alog-count">{list.length}</span>}
        </span>
      </div>
      {view === "taste" ? (
        <TasteView line={lineOf} />
      ) : (
        <>
          {forgetting && (
            <div className="alog-forget" role="alertdialog" aria-label="Forget actions">
              <div className="alog-forget-row">
                <Select value={forgetting.preset} title="Which actions to forget" options={FORGET_PRESETS} onChange={previewForget} />
                <button className="alog-forget-go" disabled={!forgetting.preview?.entries || forgetting.busy} onClick={confirmForget}>
                  Forget
                </button>
                <button className="alog-btn" title="Keep everything" onClick={() => setForgetting(null)}>
                  Cancel
                </button>
              </div>
              <div className={`alog-forget-q${forgetting.error ? " is-error" : ""}`}>
                {forgetting.error ?? (forgetting.preview ? forgetQuestion(forgetting.preview) : "Counting…")}
              </div>
            </div>
          )}
          <div className="alog-stats" title={`Over the last ${entries.length} actions`}>
            <span>you {human}</span>
            {agentEdits.map(([n, c]) => (
              <span key={n} className="is-agent">
                {n} {c}
              </span>
            ))}
            {taste.undoneAgent > 0 && (
              <span className="is-undone" title="Agent edits you undid right away">
                undone {taste.undoneAgent}
              </span>
            )}
          </div>
          <div className="alog-filters">
            <Select
              value={actor}
              title="Whose actions"
              options={[
                { value: "all", label: "Everyone" },
                { value: "human", label: "Human" },
                { value: "agent", label: "All agents" },
                ...agents.map((a) => ({ value: a, label: a })),
              ]}
              onChange={setActor}
            />
            <input
              className="alog-search"
              type="search"
              placeholder="Filter…"
              aria-label="Filter actions by text or command type"
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setText("");
              }}
            />
          </div>
          <div className="alog-kinds">
            {KINDS.map((k) => (
              <button
                key={k.kind}
                className={`alog-kind${kinds.has(k.kind) ? " is-on" : ""}`}
                title={`${k.title} (Alt-click: only these)`}
                onClick={(e) => {
                  const next = e.altKey ? new Set<Kind>([k.kind]) : new Set(kinds);
                  if (!e.altKey) {
                    if (next.has(k.kind)) next.delete(k.kind);
                    else next.add(k.kind);
                  }
                  setKinds(next);
                }}
              >
                {k.label}
              </button>
            ))}
          </div>
          <div
            ref={listRef}
            className="alog-list"
            role="log"
            aria-live="polite"
            tabIndex={0}
            aria-label="Actions: arrows move, Enter reveals, Shift+Delete undoes back to before the entry"
            aria-activedescendant={cursor >= 0 ? `alog-row-${list[cursor].entry.seq}` : undefined}
            onKeyDown={onListKey}
          >
            {failed && entries.length === 0 && <div className="muted">The action log is not reachable.</div>}
            {!failed && list.length === 0 && <div className="muted">{entries.length ? "Nothing matches the filter." : read ? "No actions yet." : "Reading the log…"}</div>}
            <AlogWindow box={listRef} count={list.length}>
              {(start, end) =>
                list.slice(start, end).map((r, j) => {
                const i = start + j;
                const undoable = r.entries.some((e) => e.action === "command");
                return (
                <div
                  key={r.entry.seq}
                  id={`alog-row-${r.entry.seq}`}
                  data-seq={r.entry.seq}
                  className={`alog-row is-${r.entry.action} is-${r.entry.actor.kind}${r.entry.what === "session_start" ? " is-session" : ""}${i === cursor ? " is-cursor" : ""}${marks.has(r.entry.seq) ? " is-marked" : ""}`}
                  title={`${inWords(r, { project, devices, names })}\n#${r.entry.seq} · ${r.entry.actor.name} via ${r.entry.source}\nCtrl/Shift-click: mark as an end of a span to forget`}
                  onClick={(e) => {
                    setCursorSeq(r.entry.seq);
                    if (e.ctrlKey || e.metaKey || e.shiftKey) toggleMark(r);
                    else open(r);
                  }}
                >
                  <span
                    className="alog-time"
                    title={relative ? stamp(r.entry.at_ms) : "Click: relative times"}
                    onClick={(e) => {
                      e.stopPropagation();
                      setRelative(!relative);
                    }}
                  >
                    {relative ? relTime(r.entry.at_ms, now) : time(r.entry.at_ms)}
                  </span>
                  <span className={`alog-actor is-${r.entry.actor.kind}`}>{r.entry.actor.kind === "human" ? "you" : r.entry.actor.name}</span>
                  <span className="alog-line">
                    <span className="alog-words">{r.line}</span>
                    {r.count > 1 && <span className="alog-repeat">×{r.count}</span>}
                  </span>
                  {undoable && (
                    <button
                      type="button"
                      tabIndex={-1}
                      className="alog-btn alog-undo-to"
                      title="Undo back to before this (Shift+Delete)"
                      aria-label="Undo back to before this"
                      disabled={busy || undosBefore(steps, r.entries) === 0}
                      onClick={(e) => {
                        e.stopPropagation();
                        void undoBefore(r);
                      }}
                    >
                      ⤺
                    </button>
                  )}
                </div>
                );
                })
              }
            </AlogWindow>
          </div>
        </>
      )}
    </div>
  );
}
