import type { ReactNode } from "react";
import type { Note } from "../../api/types";
import { NumberDrag, Select, Toggle } from "../../components";
import { NOTE_NAMES, pitchName, SCALES, SNAPS } from "./geometry";
import { CHORD_NAMES, FUNCTIONS, type NoteFunction } from "./tools";
import { TOOLS, type Tool } from "./toolset";

export type { Tool } from "./toolset";

export interface ToolbarProps {
  clipName: string;
  trackName: string;
  color: string;
  tool: Tool;
  setTool: (t: Tool) => void;
  snap: number;
  setSnap: (s: number) => void;
  root: number;
  setRoot: (r: number) => void;
  scale: string;
  setScale: (s: string) => void;
  /** Sets root and scale from the clip's notes. */
  onDetectKey?: () => void;
  /** Drawing, dragging and arrow keys stay on the scale. */
  lock: boolean;
  setLock: (on: boolean) => void;
  /** The selection's chord name(s), when it spells any. */
  chordName: string | null;
  clipLength: number;
  bar: number;
  onLength: (beats: number) => void;
  onQuantise: () => void;
  onQuantiseDialog: () => void;
  /** Quantise strength 0..1 and swing 0..0.75 (fractions of a grid step). */
  qStrength: number;
  setQStrength: (v: number) => void;
  qSwing: number;
  setQSwing: (v: number) => void;
  selectedCount: number;
  noteCount: number;
  onZoom: (factor: number) => void;
  /** Zoom to fit the selection (or the notes). */
  onFit?: () => void;
  chord: string;
  setChord: (c: string) => void;
  ghosts: boolean;
  setGhosts: (on: boolean) => void;
  /** Only the rows of the pitches the clip uses. */
  fold: boolean;
  setFold: (on: boolean) => void;
  /** Drum map mode: GM drum names, the kit's rows, notes as hits. */
  drums: boolean;
  setDrums: (on: boolean) => void;
  /** The hovered row's drum name, in drum map mode. */
  rowName: string | null;
  /** Where ghosts come from, and the choices (see ghosts.ts). */
  ghostSource?: string;
  ghostSources?: { value: string; label: string }[];
  setGhostSource?: (s: string) => void;
  chords?: boolean;
  setChords?: (on: boolean) => void;
  /** The arpeggiator's button (see ArpButton). */
  arp?: ReactNode;
  /** The strum settings' button (see StrumButton). */
  strum?: ReactNode;
  follow: boolean;
  setFollow: (on: boolean) => void;
  onFunction: (fn: NoteFunction) => void;
  /** The selection's first note, or null. */
  inspected: Note | null;
  onInspect: (field: "pitch" | "start" | "length" | "velocity", value: number) => void;
  /** More controls after Follow (step input). */
  extra?: ReactNode;
}

const pct = (v: number) => `${v}%`;

const fmtBeats = (bar: number) => (b: number) => {
  const bars = Math.floor(b / bar + 1e-9);
  const rest = Math.round((b - bars * bar) * 100) / 100;
  return rest ? `${bars}:${rest}` : `${bars} bar${bars === 1 ? "" : "s"}`;
};

/** Tools, snap, scale, clip length and quantise; chord stamp, functions and the note inspector. */
export function Toolbar(p: ToolbarProps) {
  return (
    <div className="pr-bars">
      <MainBar {...p} />
      <SubBar {...p} />
    </div>
  );
}

function SubBar(p: ToolbarProps) {
  const n = p.inspected;
  const off = !n;
  const digits = String(p.noteCount).length;
  return (
    <div className="pr-toolbar pr-subbar">
      <label className="pr-field" title="What the draw and paint tools stamp">
        Chord
        <Select value={p.chord} options={CHORD_NAMES.map((c) => ({ value: c, label: c }))} onChange={p.setChord} width={72} />
      </label>
      <select
        className="w-select pr-functions"
        value=""
        title="Apply to the selection (or every note)"
        onChange={(e) => e.target.value && p.onFunction(e.target.value as NoteFunction)}
        onKeyDown={(e) => e.stopPropagation()}
      >
        <option value="">Functions…</option>
        {FUNCTIONS.map((f) => (
          <option key={f} value={f}>
            {f}
          </option>
        ))}
      </select>
      {p.arp}
      {p.strum}
      <Toggle on={p.ghosts} onChange={p.setGhosts} label="Ghosts" wide title="Show other clips' notes behind" />
      {p.ghostSources && p.setGhostSource && (
        <Select value={p.ghostSource ?? "track"} options={p.ghostSources} onChange={p.setGhostSource} title="Ghost notes from" width={82} />
      )}
      <Toggle on={p.fold || p.drums} onChange={p.setFold} label="Fold" wide disabled={p.drums} title="Show only the rows of the pitches the clip uses" />
      <Toggle on={p.drums} onChange={p.setDrums} label="Drums" wide title="Drum map: General MIDI drum names, the kit's rows, notes as hits" />
      {p.drums && (
        <span className="pr-rowname" data-testid="pianoroll-row-name" aria-live="polite">
          {p.rowName ?? ""}
        </span>
      )}
      {p.setChords && !p.drums && <Toggle on={!!p.chords} onChange={p.setChords} label="Chords" wide title="Name the chords along the top of the grid" />}
      <Toggle on={p.follow} onChange={p.setFollow} label="Follow" wide title="Scroll with the playhead" />
      {p.extra}
      <div className={`pr-inspector${off ? " is-off" : ""}`} title={off ? "Select notes to edit them here" : "Selected notes"}>
        <label className="pr-field">
          Pitch
          <NumberDrag value={n?.pitch ?? 60} min={0} max={127} step={1} format={pitchName} width={44} disabled={off} onCommit={(v) => p.onInspect("pitch", v)} />
        </label>
        <label className="pr-field">
          Start
          <NumberDrag value={n?.start ?? 0} min={0} step={0.25} pixelsPerStep={3} width={50} disabled={off} onCommit={(v) => p.onInspect("start", v)} />
        </label>
        <label className="pr-field">
          Len
          <NumberDrag value={n?.length ?? 1} min={1 / 64} step={0.125} pixelsPerStep={3} width={50} disabled={off} onCommit={(v) => p.onInspect("length", v)} />
        </label>
        <label className="pr-field">
          Vel
          <NumberDrag
            value={Math.round((n?.velocity ?? 0.8) * 100)}
            min={1}
            max={100}
            step={1}
            pixelsPerStep={2}
            format={(v) => `${v}%`}
            parse={(t) => parseFloat(t)}
            width={44}
            disabled={off}
            onCommit={(v) => p.onInspect("velocity", v / 100)}
          />
        </label>
      </div>
      <span className="pr-chord" title={p.chordName ? `The selection spells ${p.chordName}` : undefined} aria-live="polite">
        {p.chordName && <span>{p.chordName}</span>}
      </span>
      {/* As wide with a selection as without: a wider count would break the line and push the notes down mid-click. */}
      <span
        className="pr-count"
        style={{ minWidth: `${Math.max(2 * digits + 3, digits + 6)}ch` }}
        title={p.selectedCount ? `${p.selectedCount} of ${p.noteCount} notes selected${p.chordName ? `: ${p.chordName}` : ""}` : undefined}
      >
        {p.selectedCount ? `${p.selectedCount} / ${p.noteCount}` : `${p.noteCount} ${p.noteCount === 1 ? "note" : "notes"}`}
      </span>
    </div>
  );
}

function MainBar(p: ToolbarProps) {
  return (
    <div className="pr-toolbar">
      <span className="pr-chip" style={{ background: p.color }} />
      <span className="pr-clip" title={`${p.trackName} › ${p.clipName}`}>
        {p.clipName}
      </span>
      <span className="pr-sep" />
      <div className="pr-tools" role="radiogroup" aria-label="Tool">
        {TOOLS.map((t) => (
          <button
            key={t.tool}
            className={`pr-tool${p.tool === t.tool ? " is-on" : ""}`}
            role="radio"
            aria-checked={p.tool === t.tool}
            aria-label={t.title.split(" (")[0]}
            data-tool={t.tool}
            title={t.title}
            onClick={() => p.setTool(t.tool)}
          >
            {t.icon}
          </button>
        ))}
      </div>
      <label className="pr-field" title="Snap (hold Alt while dragging to bypass)">
        Snap
        <Select value={p.snap} options={SNAPS.map((s) => ({ value: s.beats, label: s.label }))} onChange={p.setSnap} />
      </label>
      <label className="pr-field" title="Scale highlight">
        Scale
        <Select value={p.root} options={NOTE_NAMES.map((n, i) => ({ value: i, label: n }))} onChange={p.setRoot} width={46} />
        <Select value={p.scale} options={Object.keys(SCALES).map((s) => ({ value: s, label: s }))} onChange={p.setScale} width={98} />
      </label>
      {p.onDetectKey && (
        <button className="pr-btn" title="Detect the key and scale from the clip's notes" onClick={p.onDetectKey}>
          Detect
        </button>
      )}
      <Toggle
        on={p.lock && p.scale !== "Chromatic"}
        onChange={p.setLock}
        label="Lock"
        wide
        disabled={p.scale === "Chromatic"}
        title="Keep drawn and moved notes on the scale; arrow keys move by scale steps"
      />
      <label className="pr-field" title="Clip length (drag the orange marker on the ruler too)">
        Length
        <NumberDrag value={p.clipLength} min={0.25} max={4096} step={0.25} pixelsPerStep={2} format={fmtBeats(p.bar)} width={64} onCommit={p.onLength} />
      </label>
      <button className="pr-btn" title="Quantise the selection, or every note, to the grid (Q; Shift+Q also ends)" onClick={p.onQuantise}>
        Quantise
      </button>
      <button className="pr-btn" title="Quantise with grid, strength, swing, window and what moves (Alt+Q)" aria-label="Quantise…" onClick={p.onQuantiseDialog}>
        …
      </button>
      <label className="pr-field" title="Quantise strength: how far notes move toward the grid">
        Str
        <NumberDrag value={Math.round(p.qStrength * 100)} min={0} max={100} step={1} pixelsPerStep={2} format={pct} parse={(t) => parseFloat(t)} width={40} onCommit={(v) => p.setQStrength(v / 100)} />
      </label>
      <label className="pr-field" title="Quantise swing: off-beat grid steps land this much of a step late">
        Swing
        <NumberDrag value={Math.round(p.qSwing * 100)} min={0} max={75} step={1} pixelsPerStep={2} format={pct} parse={(t) => parseFloat(t)} width={40} onCommit={(v) => p.setQSwing(v / 100)} />
      </label>
      <div className="pr-view">
        {p.onFit && (
          <button className="pr-btn" title="Zoom to fit the selection, or the notes (F)" onClick={p.onFit}>
            Fit
          </button>
        )}
        <button className="pr-btn" title="Zoom out (Ctrl+wheel)" onClick={() => p.onZoom(1 / 1.5)}>
          −
        </button>
        <button className="pr-btn" title="Zoom in (Ctrl+wheel)" onClick={() => p.onZoom(1.5)}>
          +
        </button>
      </div>
    </div>
  );
}
