// Which part of the sample the clip editor draws, and how loud: the playlist's peak-bucket
// mapping (Playlist/waveform.ts) with the clip's reverse and normalize applied. Pure, no DOM.

import type { NormalizeMode, SamplePeaks } from "../../api/types";
import { bucketRange, dbToGain, rangePeak, waveColumns, type WaveColumn } from "../Playlist/waveform";

type Peaks = Pick<SamplePeaks, "sample_rate" | "frames_per_bucket" | "min" | "max">;

export interface ClipWave {
  /** Seconds per CSS px. */
  secondsPerPx: number;
  /** The clip's `offset_seconds` (content second at its left edge). */
  offsetSeconds: number;
  /** The clip's length in seconds. */
  clipSeconds: number;
  reversed: boolean;
  reverseAnchor: number;
  /** A warped clip: the file second at px from the clip's left edge (see Playlist's `WaveMap`). */
  secondsAt?: (px: number) => number;
}

/** The file seconds `[from, to)` under the clip (what a reversed clip plays backwards). */
export function fileSpan(w: ClipWave): [number, number] {
  const a = w.reversed ? w.reverseAnchor - w.offsetSeconds - w.clipSeconds : w.offsetSeconds;
  return [a, a + w.clipSeconds];
}

/**
 * Waveform columns between `from` and `to` px from the clip's left edge, `step` px wide, values
 * unscaled. A reversed clip's columns are the file's, mirrored across the clip.
 */
export function clipColumns(peaks: Peaks, w: ClipWave, from: number, to: number, step: number): WaveColumn[] {
  if (!w.reversed) return waveColumns(peaks, { secondsPerPx: w.secondsPerPx, offsetSeconds: w.offsetSeconds, secondsAt: w.secondsAt }, from, to, step);
  const width = w.clipSeconds / w.secondsPerPx;
  const [start] = fileSpan(w);
  // Column x' of the forward file run sits at width - x' - step in the clip.
  return waveColumns(peaks, { secondsPerPx: w.secondsPerPx, offsetSeconds: start }, width - to, width - from, step)
    .map((c) => ({ ...c, x: width - c.x - step }))
    .reverse();
}

/** The loudest |sample| under the clip, from the peaks (0 when silent or out of range). */
export function clipPeak(peaks: Peaks, w: ClipWave): number {
  const [a, b] = fileSpan(w);
  const r = bucketRange(0, 1, { secondsPerPx: b - a, offsetSeconds: a }, peaks);
  if (!r) return 0;
  const [lo, hi] = rangePeak(peaks, r[0], r[1]);
  return Math.max(Math.abs(lo), Math.abs(hi));
}

/** The gain normalize applies (approximated from the peaks), or 1 when it is off. */
export function normalizeGain(on: boolean, peakDb: number, peak: number): number {
  return on && peak > 1e-9 ? dbToGain(peakDb) / peak : 1;
}

/**
 * The clip's RMS level as an amplitude, approximated from the peaks: each bucket taken as a sine
 * of half its min-to-max swing (RMS = amplitude / √2). 0 when silent or out of range.
 */
export function clipRms(peaks: Peaks, w: ClipWave): number {
  const [a, b] = fileSpan(w);
  const r = bucketRange(0, 1, { secondsPerPx: b - a, offsetSeconds: a }, peaks);
  if (!r || r[1] <= r[0]) return 0;
  let sum = 0;
  for (let i = r[0]; i < r[1]; i++) {
    const amp = (peaks.max[i] - peaks.min[i]) / 2;
    sum += amp * amp;
  }
  return Math.sqrt(sum / (r[1] - r[0]) / 2);
}

/** What normalize needs to know of a clip: its mode, levels, and measured peak / RMS amplitudes. */
export interface NormalizeLevels {
  mode: NormalizeMode;
  /** The peak target (peak mode) or ceiling (rms / lufs), in dBFS. */
  peakDb: number;
  /** The RMS / LUFS target of the rms and lufs modes. */
  loudnessDb: number;
  peak: number;
  rms: number;
}

/**
 * The gain normalize applies, approximated from the peaks, or 1 when it is off. Peak mode brings
 * the peak to `peakDb`; rms and lufs bring the RMS (LUFS approximated as RMS) to `loudnessDb`,
 * the peak kept under `peakDb`, as `studio_core` does.
 */
export function normalizeGainFor(on: boolean, l: NormalizeLevels): number {
  const ceiling = normalizeGain(on, l.peakDb, l.peak);
  if (!on || l.mode === "peak" || l.peak <= 1e-9 || l.rms <= 1e-9) return ceiling;
  return Math.min(dbToGain(l.loudnessDb) / l.rms, ceiling);
}
