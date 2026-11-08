// Audio clip waveforms: which peak buckets each pixel column of a clip covers. Pure, no DOM.

import type { SamplePeaks } from "../../api/types";

/** Peak resolutions the playlist asks for, in buckets per second (the server's 1..1000). */
export const PEAK_LEVELS = [100, 1000] as const;

/** Seconds of audio one CSS pixel covers at this zoom and tempo. */
export const secondsPerPx = (pxPerBeat: number, bpm: number) => 60 / (Math.max(1e-6, bpm) * pxPerBeat);

/**
 * The coarsest peak level whose buckets are no longer than a drawn column (`colSeconds`), so a
 * column always has at least one bucket of its own; the finest level when even that is too
 * coarse.
 */
export function peakLevel(colSeconds: number, levels: readonly number[] = PEAK_LEVELS): number {
  return levels.find((l) => 1 / l <= colSeconds) ?? levels[levels.length - 1];
}

/** How a clip maps its pixels onto the sample. */
export interface WaveMap {
  /** Seconds per CSS pixel (see `secondsPerPx`). */
  secondsPerPx: number;
  /** Where in the sample the clip's left edge plays from (the clip's `offset_seconds`). */
  offsetSeconds: number;
  /**
   * For a warped clip: the sample second at `px` from the clip's left edge, through its warp
   * map (rising, not a straight line). The two fields above are then only a hint.
   */
  secondsAt?: (px: number) => number;
}

/** The sample second at `px` from the clip's left edge. */
const secondsAtPx = (map: WaveMap, px: number) => (map.secondsAt ? map.secondsAt(px) : map.offsetSeconds + px * map.secondsPerPx);

/**
 * The peak buckets `[first, end)` under the span `x0..x1` CSS px from the clip's left edge, or
 * null when the span is before the sample starts or after it ends.
 */
export function bucketRange(
  x0: number,
  x1: number,
  map: WaveMap,
  peaks: Pick<SamplePeaks, "sample_rate" | "frames_per_bucket" | "min">,
): [number, number] | null {
  const bucketSeconds = peaks.frames_per_bucket / peaks.sample_rate;
  const t0 = secondsAtPx(map, x0);
  const t1 = secondsAtPx(map, x1);
  const n = peaks.min.length;
  // A hair of tolerance so a column that ends exactly on a bucket edge does not take the next one.
  const first = Math.max(0, Math.floor(t0 / bucketSeconds + 1e-9));
  const end = Math.min(n, Math.ceil(t1 / bucketSeconds - 1e-9));
  if (end <= first) {
    // A column narrower than a bucket still shows the bucket it sits in.
    const b = Math.floor(t0 / bucketSeconds + 1e-9);
    return t1 > 0 && b >= 0 && b < n ? [b, b + 1] : null;
  }
  return [first, end];
}

/** Lowest and highest value over buckets `[first, end)`. */
export function rangePeak(peaks: Pick<SamplePeaks, "min" | "max">, first: number, end: number): [number, number] {
  let lo = Infinity;
  let hi = -Infinity;
  for (let i = first; i < end; i++) {
    if (peaks.min[i] < lo) lo = peaks.min[i];
    if (peaks.max[i] > hi) hi = peaks.max[i];
  }
  return lo <= hi ? [lo, hi] : [0, 0];
}

/** A clip's gain in dB as an amplitude factor. */
export const dbToGain = (db: number) => Math.pow(10, (Number.isFinite(db) ? db : 0) / 20);

/** One drawn column: its left edge (px from the clip's left), and the scaled min / max in -1..1. */
export interface WaveColumn {
  x: number;
  lo: number;
  hi: number;
}

/**
 * The columns of a clip's waveform between `from` and `to` CSS px from its left edge (the
 * visible part), `step` px wide (1 / devicePixelRatio for crisp lines), values scaled by `gain`
 * and clipped to -1..1. Columns past the end of the sample are left out.
 */
export function waveColumns(
  peaks: Pick<SamplePeaks, "sample_rate" | "frames_per_bucket" | "min" | "max">,
  map: WaveMap,
  from: number,
  to: number,
  step: number,
  gain = 1,
): WaveColumn[] {
  const out: WaveColumn[] = [];
  if (!(step > 0) || !(map.secondsPerPx > 0)) return out;
  // Only where the sample has audio: from its start to its end, in px from the clip's edge.
  const sampleSeconds = (peaks.min.length * peaks.frames_per_bucket) / peaks.sample_rate;
  // (A warped clip's map is not a line: its columns outside the sample find no buckets.)
  const lo = map.secondsAt ? from : Math.max(from, -map.offsetSeconds / map.secondsPerPx);
  const hi = map.secondsAt ? to : Math.min(to, (sampleSeconds - map.offsetSeconds) / map.secondsPerPx);
  const clamp = (v: number) => Math.max(-1, Math.min(1, v * gain));
  for (let x = Math.floor(lo / step) * step; x < hi; x += step) {
    const r = bucketRange(Math.max(x, lo), Math.min(x + step, hi), map, peaks);
    if (!r) continue;
    const [min, max] = rangePeak(peaks, r[0], r[1]);
    out.push({ x, lo: clamp(min), hi: clamp(max) });
  }
  return out;
}
