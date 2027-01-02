import { soundName } from "../../lib/soundName";
import type { FadeCurve, NormalizeMode } from "../../api/types";
import { NumberDrag, Select, Toggle } from "../../components";
import { formatDb, parseDb } from "../../components/scale";
import { FADE_CURVES, NORMALIZE_MAX_DB, NORMALIZE_MIN_DB, NORMALIZE_MODES, type FadeEdge, type PropsChange } from "./geometry";
import { MAX_LEVEL_DB, MIN_LEVEL_DB } from "./level";
import { MAX_THRESHOLD_DB, MIN_THRESHOLD_DB } from "./silence";

export interface ToolbarProps {
  clipName: string;
  trackName: string;
  source: string;
  color: string;
  gainDb: number;
  onGain: (db: number) => void;
  fadeIn: number;
  fadeOut: number;
  fadeInCurve: FadeCurve;
  fadeOutCurve: FadeCurve;
  /** Longest a fade may be (the clip, less the other fade), per edge. */
  maxFade: (edge: FadeEdge) => number;
  onFade: (edge: FadeEdge, beats: number) => void;
  reversed: boolean;
  normalize: boolean;
  normalizePeakDb: number;
  normalizeMode: NormalizeMode;
  /** The RMS (dBFS) / LUFS target of the rms and lufs modes. */
  normalizeLoudnessDb: number;
  removeDc: boolean;
  onProps: (change: PropsChange) => void;
  points: number;
  onClearEnvelope: () => void;
  canSplit: boolean;
  onSplit: () => void;
  onFit: () => void;
  onZoom: (factor: number) => void;
  /** Transient markers shown, their sensitivity (0..1) and how many there are (null: fetching). */
  transients: boolean;
  onTransients: (on: boolean) => void;
  sensitivity: number;
  onSensitivity: (v: number) => void;
  hitCount: number | null;
  /** Slice the clip at its transients / into a sampler (server tools, one undo step each). */
  onSlice: () => void;
  onToSampler: () => void;
  /** Strip silence below `thresholdDb` (a server tool, one undo step). */
  thresholdDb: number;
  onThreshold: (db: number) => void;
  onStripSilence: () => void;
  /** Ride the gain envelope toward `levelDb` (dBFS RMS; a server tool, one undo step). */
  levelDb: number;
  onLevelDb: (db: number) => void;
  onLevel: () => void;
}

const fmtBeats = (b: number) => (b > 0 ? `${Math.round(b * 100) / 100}b` : "off");
/** Clip gain, fades and their curves, reverse / normalize / DC, envelope, split, zoom. */
export function Toolbar(p: ToolbarProps) {
  const loudness = p.normalizeMode !== "peak";
  const fade = (edge: FadeEdge, label: string, value: number, curve: FadeCurve, field: "fade_in_curve" | "fade_out_curve") => (
    <label className="pr-field" title={`Fade ${edge} length in beats and its curve (drag the handle at the top ${edge === "in" ? "left" : "right"}; right-click it for curves)`}>
      {label}
      <NumberDrag value={value} min={0} max={p.maxFade(edge)} step={0.0625} pixelsPerStep={2} format={fmtBeats} width={46} onCommit={(v) => p.onFade(edge, v)} />
      {value > 0 && <Select value={curve} options={FADE_CURVES} onChange={(c) => p.onProps({ [field]: c })} title={`Fade ${edge} curve`} width={92} />}
    </label>
  );
  // The file's name says something only when the clip is not called after it (a library sample's
  // file adds its tempo and key); then the clip's own name takes the room.
  const file = soundName(p.source);
  return (
    <div className="pr-toolbar ac-toolbar">
      <span className="pr-chip" style={{ background: p.color }} />
      <span className="pr-clip" title={`${p.trackName} › ${p.clipName}\n${p.source}`}>
        {p.clipName}
      </span>
      {!file.startsWith(p.clipName) && (
        <span className="ac-source" title={p.source}>
          {file}
        </span>
      )}
      <span className="pr-sep" />
      <label className="pr-field" title="Clip gain (or drag the gain line up and down)">
        Gain
        <NumberDrag
          value={p.gainDb}
          min={-60}
          max={24}
          step={0.1}
          pixelsPerStep={1}
          format={(v) => formatDb(v)}
          parse={(t) => parseDb(t) ?? NaN}
          width={58}
          onCommit={p.onGain}
        />
      </label>
      {fade("in", "In", p.fadeIn, p.fadeInCurve, "fade_in_curve")}
      {fade("out", "Out", p.fadeOut, p.fadeOutCurve, "fade_out_curve")}
      <span className="pr-sep" />
      <Toggle on={p.reversed} onChange={(reversed) => p.onProps({ reversed })} label="Reverse" wide title="Play the clip backwards (the same audio stays under it)" />
      <span className="ac-pair">
        <Toggle
          on={p.normalize}
          onChange={(normalize) => p.onProps({ normalize })}
          label="Normalise"
          wide
          title={
            loudness
              ? `Scale the clip so its ${p.normalizeMode === "rms" ? "RMS level" : "integrated loudness"} meets the target beside, its peak kept under the ceiling`
              : "Scale the clip so its loudest sample peaks at the level beside"
          }
        />
        {p.normalize && (
          <>
            <Select
              value={p.normalizeMode}
              options={NORMALIZE_MODES}
              onChange={(normalize_mode) => p.onProps({ normalize_mode })}
              title="Normalise mode: the peak, the RMS level or the integrated loudness (EBU R128)"
              label="Normalise mode"
              width={62}
            />
            {loudness && (
              <NumberDrag
                value={p.normalizeLoudnessDb}
                min={NORMALIZE_MIN_DB}
                max={NORMALIZE_MAX_DB}
                step={0.1}
                pixelsPerStep={2}
                format={(v) => (p.normalizeMode === "lufs" ? `${v.toFixed(1)} LUFS` : formatDb(v))}
                parse={(t) => parseDb(t.replace(/\s*lufs$/i, "")) ?? NaN}
                width={66}
                  title={p.normalizeMode === "lufs" ? "Normalise loudness target (LUFS)" : "Normalise RMS target (dBFS)"}
                onCommit={(normalize_loudness_db) => p.onProps({ normalize_loudness_db })}
              />
            )}
            <label className="pr-field" title={loudness ? "Normalise peak ceiling: the gain stops where the peak reaches it" : "Normalise peak level"}>
              {loudness && "Ceiling"}
              <NumberDrag
                value={p.normalizePeakDb}
                min={NORMALIZE_MIN_DB}
                max={NORMALIZE_MAX_DB}
                step={0.1}
                pixelsPerStep={2}
                format={(v) => formatDb(v)}
                parse={(t) => parseDb(t) ?? NaN}
                width={52}
                  title={loudness ? "Normalise peak ceiling" : "Normalise peak level"}
                onCommit={(normalize_peak_db) => p.onProps({ normalize_peak_db })}
              />
            </label>
          </>
        )}
      </span>
      <Toggle on={p.removeDc} onChange={(remove_dc) => p.onProps({ remove_dc })} label="DC" wide title="Remove DC offset" />
      <span className="pr-sep" />
      <button className="pr-btn" disabled={!p.canSplit} title="Split the clip at the playhead (when it is inside the clip)" onClick={p.onSplit}>
        Split at playhead
      </button>
      <span className="pr-sep" />
      <span className="ac-pair">
        <Toggle on={p.transients} onChange={p.onTransients} label="Transients" wide title="Show the clip's detected hits as markers" />
        <NumberDrag
          value={p.sensitivity}
          min={0}
          max={1}
          step={0.01}
          pixelsPerStep={2}
          format={(v) => `${Math.round(v * 100)}%`}
          parse={(t) => Number(t.replace("%", "")) / 100}
          width={44}
          title="Transient sensitivity: higher finds softer hits (also used by Slice and To sampler)"
          onCommit={p.onSensitivity}
        />
        {p.transients && (
          <span className="pr-count" title="Transients found">
            {p.hitCount === null ? "…" : `${p.hitCount} hit${p.hitCount === 1 ? "" : "s"}`}
          </span>
        )}
      </span>
      <button className="pr-btn" title="Cut the clip into pieces at its transients (zero-crossing cuts)" onClick={p.onSlice}>
        Slice
      </button>
      <button className="pr-btn" title="Slice at the transients into a sampler on a new instrument track, with a MIDI clip that plays them back" onClick={p.onToSampler}>
        To sampler
      </button>
      <span className="pr-sep" />
      <span className="ac-pair">
        <button className="pr-btn" title="Cut out the quiet stretches, keeping the parts above the threshold beside (short fades on the cuts)" onClick={p.onStripSilence}>
          Strip silence
        </button>
        <NumberDrag
          value={p.thresholdDb}
          min={MIN_THRESHOLD_DB}
          max={MAX_THRESHOLD_DB}
          step={0.5}
          pixelsPerStep={2}
          format={(v) => formatDb(v)}
          parse={(t) => parseDb(t) ?? NaN}
          width={58}
          title="Strip silence threshold: quieter than this counts as silence"
          onCommit={p.onThreshold}
        />
      </span>
      <span className="pr-sep" />
      <span className="ac-pair">
        <button className="pr-btn" title="Draw a gain envelope that rides the clip toward the RMS level beside (replaces the envelope; quiet stretches are left alone)" onClick={p.onLevel}>
          Level
        </button>
        <NumberDrag
          value={p.levelDb}
          min={MIN_LEVEL_DB}
          max={MAX_LEVEL_DB}
          step={0.5}
          pixelsPerStep={2}
          format={(v) => formatDb(v)}
          parse={(t) => parseDb(t) ?? NaN}
          width={58}
          title="Level target: the RMS level (dBFS) the gain envelope brings the clip toward"
          onCommit={p.onLevelDb}
        />
      </span>
      <span className="pr-fill" />
      {p.points > 0 && (
        <span className="ac-pair">
          <span className="pr-count" title="Gain envelope: click the gain line to add a point, drag to move, double-click or Delete to remove">
            {p.points} gain pt{p.points === 1 ? "" : "s"}
          </span>
          <button className="pr-btn" title="Clear the gain envelope" onClick={p.onClearEnvelope}>
            Clear
          </button>
        </span>
      )}
      <span className="ac-pair">
        <button className="pr-btn" title="Fit the clip to the view" onClick={p.onFit}>
          Fit
        </button>
        <button className="pr-btn" title="Zoom out (Ctrl+wheel)" onClick={() => p.onZoom(1 / 1.5)}>
          −
        </button>
        <button className="pr-btn" title="Zoom in (Ctrl+wheel)" onClick={() => p.onZoom(1.5)}>
          +
        </button>
      </span>
    </div>
  );
}
