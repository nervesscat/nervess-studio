// The audio clip editor's warp row: follow the tempo, how to stretch, the sample's own tempo,
// and pitch independent of speed. Each control is one command.

import type { Warp, WarpMode } from "../../api/types";
import { NumberDrag, Segmented, Toggle } from "../../components";
import { WARP_MODES } from "../../lib/warp";
import { scaledBpm } from "./warp";

const MODE_LABELS = ["Tonal", "Beats", "Repitch"];
const MODE_HINTS = [
  "For melodies, vocals, pads and full mixes: the pitch stays",
  "For drums and loops: hits stay tight, the pitch stays",
  "Like tape: slower is also lower",
];
const signed = (v: number, unit: string) => `${v > 0 ? "+" : ""}${v} ${unit}`;

export interface WarpBarProps {
  warp: Warp;
  /** The project's tempo: the original tempo shown until one is set. */
  bpm: number;
  markers: number;
  onWarp: (change: { enabled?: boolean; original_bpm?: number; mode?: WarpMode }) => void;
  onPitch: (change: { transpose?: number; cents?: number; preserve_formants?: boolean }) => void;
  /** Resize the clip to its sample (null when it cannot: unwarped, or the length is unknown). */
  onFit: (() => void) | null;
  /** Set the project's tempo to the clip's original tempo. */
  onSongTempo: (bpm: number) => void;
  /** The tempo the sample's file name states, if any: what Warp starts from. */
  named?: number;
  /** Find the original tempo, from that name or the audio (on the server, which reads the sample). */
  onDetect: () => void;
  /** Pin the clip's transients to the grid with warp markers. */
  onQuantize: () => void;
  onClearMarkers: () => void;
  /** Points of the gain envelope drawn over the clip. */
  points: number;
  onClearEnvelope: () => void;
}

export function WarpBar(p: WarpBarProps) {
  const w = p.warp;
  const orig = w.original_bpm ?? p.named ?? p.bpm;
  return (
    <div className="pr-toolbar ac-toolbar ac-warp">
      <Toggle on={w.enabled} onChange={(on) => (on && w.original_bpm === undefined && p.named ? p.onDetect() : p.onWarp({ enabled: on }))} label="Warp" wide title="Follow the project's tempo (stretch the sample to it)" />
      <Segmented label="Stretch mode" showLabel={false} value={WARP_MODES.indexOf(w.mode)} options={MODE_LABELS} hints={MODE_HINTS} onChange={(i) => p.onWarp({ mode: WARP_MODES[i] })} />
      <label className="pr-field" title="The tempo the sample was played at">
        Orig
        <NumberDrag value={orig} min={20} max={999} step={0.1} width={52} onCommit={(v) => p.onWarp({ original_bpm: v })} />
      </label>
      <button type="button" className="pr-btn" onClick={() => p.onWarp({ original_bpm: scaledBpm(orig, 0.5) })} title="Halve the original tempo (it was found at double time)">
        ½×
      </button>
      <button type="button" className="pr-btn" onClick={() => p.onWarp({ original_bpm: scaledBpm(orig, 2) })} title="Double the original tempo (it was found at half time)">
        2×
      </button>
      <button type="button" className="pr-btn" disabled={!p.onFit} onClick={() => p.onFit?.()} title="Resize the clip to end where its sample ends, at the warped speed">
        Fit clip
      </button>
      <button
        type="button"
        className="pr-btn"
        disabled={w.original_bpm === undefined || w.original_bpm === p.bpm}
        onClick={() => w.original_bpm !== undefined && p.onSongTempo(w.original_bpm)}
        title="Set the project's tempo to this clip's original tempo"
      >
        → Song
      </button>
      <button type="button" className="pr-btn" onClick={p.onDetect} title="Find the original tempo from the file's name or the audio, and follow the project's tempo">
        Detect
      </button>
      <button type="button" className="pr-btn" onClick={p.onQuantize} title="Pin each hit to the nearest sixteenth with a warp marker (replaces the markers)">
        Quantise
      </button>
      <span className="pr-sep" />
      <label className="pr-field" title="Transpose in semitones, without changing speed">
        Pitch
        <NumberDrag value={w.transpose} min={-48} max={48} step={1} width={44} format={(v) => signed(v, "st")} onCommit={(v) => p.onPitch({ transpose: v })} />
      </label>
      <label className="pr-field" title="Fine pitch in cents">
        Fine
        <NumberDrag value={w.cents} min={-100} max={100} step={1} width={44} format={(v) => signed(v, "ct")} onCommit={(v) => p.onPitch({ cents: v })} />
      </label>
      {(w.preserve_formants || w.transpose !== 0 || w.cents !== 0) && (
        <Toggle on={w.preserve_formants} onChange={(on) => p.onPitch({ preserve_formants: on })} label="Formants" wide title="Keep a voice's character when transposing" />
      )}
      <span className="pr-fill" />
      {/* What a click on the clip has made is counted here, where there is room: in the row above it
          made a new line, and the clip moved away under the pointer. */}
      {p.points > 0 && (
        <button type="button" className="pr-btn" onClick={p.onClearEnvelope} title="Remove the gain envelope. Click the gain line to add a point, drag one to move it, double-click or Delete to remove it">
          Clear gain points ({p.points})
        </button>
      )}
      {p.markers > 0 && (
        <button type="button" className="pr-btn" onClick={p.onClearMarkers} title={`Remove the ${p.markers} warp marker${p.markers === 1 ? "" : "s"}`}>
          Clear markers ({p.markers})
        </button>
      )}
    </div>
  );
}
