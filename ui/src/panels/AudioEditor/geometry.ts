// The audio editor's view maths: clip beats ↔ pixels, warp marker hits, and the waveform drawn
// through the clip's warp. Pure, no DOM.

import type { Clip, SamplePeaks, WarpMarker } from "../../api/types";
import { warpMap, warpOf, type WarpMap } from "../../lib/warp";

/** Heights of the bar ruler and of the marker strip under it, in CSS px. */
export const RULER_H = 18;
export const MARKER_H = 16;
/** How near (px) a pointer must be to grab a marker. */
export const HIT_PX = 5;

export interface View {
  /** CSS px per beat. */
  beatPx: number;
  /** The clip beat at the left edge. */
  scrollBeat: number;
  width: number;
  height: number;
}

export const xOf = (v: View, beat: number) => (beat - v.scrollBeat) * v.beatPx;
export const beatOf = (v: View, x: number) => v.scrollBeat + x / Math.max(1e-6, v.beatPx);

export function clampView(v: View): View {
  return { ...v, beatPx: Math.min(Math.max(v.beatPx, 4), 2000) };
}

/** Zooms around `x` by `factor`, keeping the beat under it in place. */
export function zoomAt(v: View, x: number, factor: number): View {
  const at = beatOf(v, x);
  const beatPx = Math.min(Math.max(v.beatPx * factor, 4), 2000);
  return { ...v, beatPx, scrollBeat: at - x / beatPx };
}

/** The view that fits a clip of `length` beats into `width` px with a small margin. */
export function fitView(width: number, height: number, length: number): View {
  const usable = Math.max(40, width - 24);
  const beatPx = usable / Math.max(length, 1);
  return clampView({ beatPx, scrollBeat: -12 / beatPx, width, height });
}

type AudioClip = Clip & { content: Extract<Clip["content"], { type: "audio" }> };

export const isAudio = (c: Clip): c is AudioClip => c.content.type === "audio";

/**
 * Clip beats → sample seconds for drawing: through the warp map when the clip follows the
 * tempo, else at the project's tempo from the clip's offset (as it plays unwarped).
 */
export function clipTimeMap(clip: AudioClip, bpm: number, markers?: readonly WarpMarker[]): WarpMap {
  const w = warpOf(clip.content);
  if (w.enabled) return warpMap(w, clip.content.offset_seconds, bpm, markers);
  // An unwarped clip runs at the project's tempo against its own: one beat is 60 / bpm seconds.
  return warpMap({ ...w, markers: [], original_bpm: bpm }, clip.content.offset_seconds, bpm, []);
}

/** The marker under `x` (nearest within `HIT_PX`), if any. */
export function hitMarker(v: View, markers: readonly WarpMarker[], x: number): WarpMarker | null {
  let best: WarpMarker | null = null;
  let dist = HIT_PX + 1;
  for (const m of markers) {
    const d = Math.abs(xOf(v, m.beat) - x);
    if (d < dist) {
      dist = d;
      best = m;
    }
  }
  return dist <= HIT_PX ? best : null;
}

/** One waveform column: x and the min / max under it (-1..1), or none past the sample's ends. */
export interface Column {
  x: number;
  lo: number;
  hi: number;
}

/**
 * The waveform's columns, `step` px wide across the view, each covering the sample seconds its
 * clip beats map to (so a stretched part of the sample is drawn stretched).
 */
export function columns(
  v: View,
  map: WarpMap,
  peaks: Pick<SamplePeaks, "sample_rate" | "frames_per_bucket" | "min" | "max">,
  gain = 1,
  step = 1,
): Column[] {
  const out: Column[] = [];
  const bucket = peaks.frames_per_bucket / peaks.sample_rate;
  const n = peaks.min.length;
  for (let x = 0; x < v.width; x += step) {
    const s0 = map.secondsAt(beatOf(v, x));
    const s1 = map.secondsAt(beatOf(v, x + step));
    const a = Math.floor(Math.min(s0, s1) / bucket);
    const b = Math.max(a + 1, Math.ceil(Math.max(s0, s1) / bucket));
    if (b <= 0 || a >= n) continue;
    let lo = Infinity;
    let hi = -Infinity;
    for (let i = Math.max(0, a); i < Math.min(n, b); i++) {
      lo = Math.min(lo, peaks.min[i]);
      hi = Math.max(hi, peaks.max[i]);
    }
    if (lo > hi) continue;
    out.push({ x, lo: Math.max(-1, lo * gain), hi: Math.min(1, hi * gain) });
  }
  return out;
}

/** Grid lines across the view: every `step` beats of the arrangement (clip beats returned). */
export function gridBeats(v: View, clipStart: number, step: number): number[] {
  if (!(step > 0)) return [];
  const first = Math.ceil((clipStart + beatOf(v, 0)) / step) * step;
  const last = clipStart + beatOf(v, v.width);
  const out: number[] = [];
  for (let b = first; b <= last + 1e-9 && out.length < 4000; b += step) out.push(b - clipStart);
  return out;
}

/** The original tempo times `factor` (×2 / ÷2 for a detection that found half or double time), kept in 20..999. */
export function scaledBpm(bpm: number, factor: number): number {
  return Math.min(999, Math.max(20, Math.round(bpm * factor * 1000) / 1000));
}

/**
 * The length (beats) at which a warped clip ends where its sample does (`sampleSeconds` long),
 * to a thousandth of a beat; null when its sample ends before the clip starts.
 */
export function fitLength(clip: AudioClip, bpm: number, sampleSeconds: number): number | null {
  const end = clipTimeMap(clip, bpm).beatAt(sampleSeconds);
  return Number.isFinite(end) && end > 1e-3 ? Math.round(end * 1000) / 1000 : null;
}
