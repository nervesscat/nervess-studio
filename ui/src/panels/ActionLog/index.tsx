import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../api/client";
import type { ActionEntry } from "../../api/types";
import { Select } from "../../components";
import { useStudio } from "../../store";
import { agentNames, rows, targetOf, type Filter, type Kind, type Row } from "./describe";
import "./actionlog.css";

const LIMIT = 400;
const POLL_MS = 4000;

const KINDS: { kind: Kind; label: string; title: string }[] = [
  { kind: "edit", label: "Edits", title: "Commands that changed the project" },
  { kind: "history", label: "Undo", title: "Undo and redo" },
  { kind: "event", label: "Events", title: "Play, audition, preset browsing… (taste signals)" },
  { kind: "rejected", label: "Rejected", title: "Commands the studio refused" },
];

const time = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false });

/** The live action log: who did what, newest first, filterable by actor, kind and text. */
export function ActionLog() {
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const select = useStudio((s) => s.select);
  const [entries, setEntries] = useState<ActionEntry[]>([]);
  const [failed, setFailed] = useState(false);
  const [actor, setActor] = useState("all");
  const [kinds, setKinds] = useState<Set<Kind>>(() => new Set(["edit", "history", "event", "rejected"]));
  const [text, setText] = useState("");
  const inflight = useRef(false);

  const refresh = useRef(() => {});
  refresh.current = () => {
    if (inflight.current) return;
    inflight.current = true;
    api
      .actions(LIMIT)
      .then((e) => {
        setEntries(Array.isArray(e) ? e : []);
        setFailed(false);
      })
      .catch(() => setFailed(true))
      .finally(() => {
        inflight.current = false;
      });
  };

  // Every project change is an action: refetch shortly after one, and poll for events.
  const revision = project?.revision;
  useEffect(() => {
    const t = setTimeout(() => refresh.current(), 120);
    return () => clearTimeout(t);
  }, [revision]);
  useEffect(() => {
    const t = setInterval(() => document.visibilityState !== "hidden" && refresh.current(), POLL_MS);
    return () => clearInterval(t);
  }, []);

  const filter: Filter = { actor, kinds, text };
  const list = useMemo(() => rows(entries, { project, devices }, filter), [entries, project, devices, actor, kinds, text]);
  const agents = useMemo(() => agentNames(entries), [entries]);

  const open = (r: Row) => {
    const t = targetOf(r.entry, project);
    if (!project) return;
    const patch: Parameters<typeof select>[0] = {};
    if (t.track !== undefined && project.tracks.some((x) => x.id === t.track)) patch.selectedTrack = t.track;
    if (t.clip !== undefined && project.clips.some((x) => x.id === t.clip)) {
      patch.selectedClip = t.clip;
      patch.selectedClips = [t.clip];
    }
    if (t.device !== undefined) patch.selectedDevice = t.device;
    if (Object.keys(patch).length) select(patch);
  };

  return (
    <div className="panel alog">
      <div className="panel-title alog-title">
        <span>Action log</span>
        <span className="alog-count">{list.length}</span>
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
          placeholder="Filter…"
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
      <div className="alog-list" role="log" aria-live="polite">
        {failed && entries.length === 0 && <div className="muted">The action log is not reachable.</div>}
        {!failed && list.length === 0 && <div className="muted">{entries.length ? "Nothing matches the filter." : "No actions yet."}</div>}
        {list.map((r) => (
          <div
            key={r.entry.seq}
            className={`alog-row is-${r.entry.action} is-${r.entry.actor.kind}`}
            title={`#${r.entry.seq} · ${r.entry.actor.name} via ${r.entry.source}${r.entry.error ? `\n${r.entry.error}` : ""}`}
            onClick={() => open(r)}
          >
            <span className="alog-time">{time(r.entry.at_ms)}</span>
            <span className={`alog-actor is-${r.entry.actor.kind}`}>{r.entry.actor.kind === "human" ? "you" : r.entry.actor.name}</span>
            <span className="alog-line">
              {r.line}
              {r.count > 1 && <span className="alog-repeat">×{r.count}</span>}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
