import { NumberDrag, Select } from "../../components";
import { NOTE_NAMES, SCALES, SNAPS } from "./geometry";

export type Tool = "draw" | "select";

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
  clipLength: number;
  bar: number;
  onLength: (beats: number) => void;
  onQuantise: () => void;
  selectedCount: number;
  noteCount: number;
  onZoom: (factor: number) => void;
}

const fmtBeats = (bar: number) => (b: number) => {
  const bars = Math.floor(b / bar + 1e-9);
  const rest = Math.round((b - bars * bar) * 100) / 100;
  return rest ? `${bars}:${rest}` : `${bars} bar${bars === 1 ? "" : "s"}`;
};

/** Tools, snap, scale, clip length and quantise for the piano roll. */
export function Toolbar(p: ToolbarProps) {
  return (
    <div className="pr-toolbar">
      <span className="pr-chip" style={{ background: p.color }} />
      <span className="pr-clip" title={`${p.trackName} › ${p.clipName}`}>
        {p.clipName}
      </span>
      <span className="pr-sep" />
      <div className="pr-tools" role="radiogroup" aria-label="Tool">
        <button className={`pr-tool${p.tool === "draw" ? " is-on" : ""}`} title="Draw (B): click to add, drag to set length" onClick={() => p.setTool("draw")}>
          ✎
        </button>
        <button className={`pr-tool${p.tool === "select" ? " is-on" : ""}`} title="Select (V): click or drag a marquee" onClick={() => p.setTool("select")}>
          ⬚
        </button>
      </div>
      <label className="pr-field" title="Snap (hold Alt while dragging to bypass)">
        Snap
        <Select value={p.snap} options={SNAPS.map((s) => ({ value: s.beats, label: s.label }))} onChange={p.setSnap} />
      </label>
      <label className="pr-field" title="Scale highlight">
        Scale
        <Select value={p.root} options={NOTE_NAMES.map((n, i) => ({ value: i, label: n }))} onChange={p.setRoot} width={46} />
        <Select value={p.scale} options={Object.keys(SCALES).map((s) => ({ value: s, label: s }))} onChange={p.setScale} />
      </label>
      <label className="pr-field" title="Clip length (drag the orange marker on the ruler too)">
        Length
        <NumberDrag value={p.clipLength} min={0.25} max={4096} step={0.25} pixelsPerStep={2} format={fmtBeats(p.bar)} width={64} onCommit={p.onLength} />
      </label>
      <button className="pr-btn" title="Quantise the selection, or every note, to the grid (Q; Shift+Q also ends)" onClick={p.onQuantise}>
        Quantise
      </button>
      <span className="pr-fill" />
      <span className="pr-count">
        {p.selectedCount ? `${p.selectedCount} / ` : ""}
        {p.noteCount} notes
      </span>
      <button className="pr-btn" title="Zoom out (Ctrl+wheel)" onClick={() => p.onZoom(1 / 1.5)}>
        −
      </button>
      <button className="pr-btn" title="Zoom in (Ctrl+wheel)" onClick={() => p.onZoom(1.5)}>
        +
      </button>
    </div>
  );
}
