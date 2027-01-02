import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, isMissing } from "../../api/client";
import { errorText } from "../../overlays/toasts";
import type { MonitoredMidi } from "../../api/types";
import { Segmented, Select } from "../../components";
import { EmptyState } from "../../components/EmptyState";
import { useStudio } from "../../store";
import {
  ALL_CATEGORIES,
  CATEGORIES,
  CATEGORY_LABELS,
  type Category,
  categoryOf,
  channelOf,
  cleared,
  describeData,
  EMPTY_VIEW,
  filterMessages,
  hexOf,
  kindLabel,
  mergePage,
  type MonitorView,
  timeOf,
} from "./monitor";
import "./midimonitor.css";
import { Loading } from "../../components/Loading";

/** How often the open, unpaused monitor asks the studio for new messages. */
const POLL_MS = 100;
/** Rows drawn at most (the newest); the rest stay in the list for filters. */
const DRAWN = 500;

/**
 * The MIDI monitor tab: every message from the connected inputs as it arrives (newest at the
 * bottom), raw or decoded, filtered by kind and port. Pausing freezes the list; what arrives
 * meanwhile (the studio keeps the last 256) shows on resume.
 */
export function MidiMonitor() {
  const visible = useStudio((s) => s.ui.bottomOpen && s.ui.bottomTab === "midimon");
  const io = useStudio((s) => s.io);
  const available = useStudio((s) => s.ioAvailable);
  const [view, setView] = useState<MonitorView>(EMPTY_VIEW);
  const [paused, setPaused] = useState(false);
  const [hex, setHex] = useState(false);
  const [categories, setCategories] = useState<ReadonlySet<Category>>(ALL_CATEGORIES);
  const [port, setPort] = useState<string>("");
  const [failed, setFailed] = useState<string | null>(null);
  const since = useRef(0);
  since.current = view.since;

  useEffect(() => {
    if (!visible || paused) return;
    let stop = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const page = await api.io.midiMonitor(since.current);
        if (stop) return;
        setFailed(null);
        setView((v) => mergePage(v, page));
      } catch (e) {
        if (!stop) setFailed(isMissing(e) ? "This studio has no MIDI monitor (an older server)." : `Could not read the MIDI messages, trying again: ${errorText(e)}`);
      }
      if (!stop) timer = setTimeout(poll, POLL_MS);
    };
    void poll();
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [visible, paused]);

  const shown = useMemo(() => filterMessages(view.messages, { categories, port: port || null }).slice(-DRAWN), [view.messages, categories, port]);

  // Follow the newest message while scrolled to the bottom.
  const list = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);
  useLayoutEffect(() => {
    const el = list.current;
    if (el && atBottom.current) el.scrollTop = el.scrollHeight;
  }, [shown]);

  const ports = useMemo(() => {
    const ids = new Set(io?.midi_inputs.map((p) => p.id) ?? []);
    for (const m of view.messages) ids.add(m.port);
    const name = (id: string) => io?.midi_inputs.find((p) => p.id === id)?.name ?? id;
    return [{ value: "", label: "All ports" }, ...[...ids].map((id) => ({ value: id, label: name(id) }))];
  }, [io, view.messages]);

  const toggle = (c: Category, only: boolean) =>
    setCategories((cur) => {
      if (only) return cur.size === 1 && cur.has(c) ? ALL_CATEGORIES : new Set([c]);
      const next = new Set(cur);
      if (next.has(c)) next.delete(c);
      else next.add(c);
      return next;
    });

  const connected = io?.midi_inputs.some((p) => p.connected) ?? false;
  return (
    <div className="panel mmon" data-testid="midi-monitor">
      <div className="mmon-bar">
        <span className="mmon-label">MIDI monitor</span>
        <button className={`mmon-btn${paused ? " is-on" : ""}`} aria-pressed={paused} title="Freeze the list (messages keep arriving)" onClick={() => setPaused(!paused)}>
          {paused ? "Resume" : "Pause"}
        </button>
        <button className="mmon-btn" title="Clear the list" onClick={() => setView(cleared)}>
          Clear
        </button>
        <div className="mmon-kinds" role="group" aria-label="Kinds shown">
          {CATEGORIES.map((c) => (
            <button
              key={c}
              className={`mmon-kind${categories.has(c) ? " is-on" : ""}`}
              aria-pressed={categories.has(c)}
              title="Click to show or hide; Alt-click to show only these"
              onClick={(e) => toggle(c, e.altKey)}
            >
              {CATEGORY_LABELS[c]}
            </button>
          ))}
        </div>
        <Select<string> value={port} options={ports} onChange={setPort} title="Port" />
        <Segmented value={hex ? 1 : 0} options={["Decoded", "Hex"]} onChange={(i) => setHex(i === 1)} />
        <span className="tabbar-fill" />
        {view.dropped > 0 && (
          <span className="mmon-count is-lost" title="Messages that arrived faster than the monitor could show them (or while paused)">
            {view.dropped} not shown
          </span>
        )}
        <span className="mmon-count">
          {shown.length}/{view.messages.length}
        </span>
      </div>
      <div
        ref={list}
        className="mmon-list"
        onScroll={(e) => {
          const el = e.currentTarget;
          atBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 4;
        }}
      >
        <div className="mmon-row mmon-head">
          <span className="mmon-time">Time s</span>
          <span>Port</span>
          <span>Kind</span>
          <span className="mmon-ch">Ch</span>
          <span>{hex ? "Bytes" : "Data"}</span>
        </div>
        {failed && <div className="mmon-empty">{failed}</div>}
        {!failed && view.messages.length === 0 && (
          <div className="mmon-empty">
            {!io && available === null ? (
              <Loading />
            ) : connected ? (
              <EmptyState title="Waiting for MIDI…" hint="Play a note or move a knob: each message shows here." />
            ) : (
              <EmptyState
                title="No MIDI input connected"
                hint="Connect a keyboard or controller to see every message it sends."
                actions={<button onClick={() => useStudio.getState().setUi({ bottomOpen: true, bottomTab: "input" })}>Open Input</button>}
              />
            )}
          </div>
        )}
        {shown.map((m) => (
          <Row key={m.seq} m={m} hex={hex} />
        ))}
      </div>
    </div>
  );
}

function Row({ m, hex }: { m: MonitoredMidi; hex: boolean }) {
  return (
    <div className={`mmon-row mmon-k-${categoryOf(m.kind)}`} title={hex ? describeData(m) : hexOf(m)}>
      <span className="mmon-time">{timeOf(m)}</span>
      <span className="mmon-port">{m.port}</span>
      <span className="mmon-kindcol">{kindLabel(m.kind)}</span>
      <span className="mmon-ch">{channelOf(m)}</span>
      <span>{hex ? hexOf(m) : describeData(m)}</span>
    </div>
  );
}
