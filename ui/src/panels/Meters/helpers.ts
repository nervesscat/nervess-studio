// Pure helpers for the master meters panel: dB maths, scales, readouts and the clip hold.
// No React or canvas here.

import type { LoudnessReadout, MasterAnalysis, MeterFrame, StereoLevel } from "../../api/types";

/** A frame older than this reads as silence (the stream stops shortly after the sound does). */
export const STALE_MS = 300;

/** The level bars' range. */
export const LEVEL_MIN_DB = -60;
export const LEVEL_MAX_DB = 6;
/** The spectrum's range. */
export const SPECTRUM_MIN_DB = -72;
export const SPECTRUM_MAX_DB = 0;
/** Shown for a readout with no data. */
export const NO_DATA = "—";

const clamp = (v: number, lo: number, hi: number) => (v < lo ? lo : v > hi ? hi : v);

/** Linear → dBFS (-Infinity for silence). */
export const toDb = (x: number): number => (x > 0 ? 20 * Math.log10(x) : -Infinity);

/** dB → 0..1 along a scale from `min` to `max` (0 for -inf). */
export function dbPos(db: number, min = LEVEL_MIN_DB, max = LEVEL_MAX_DB): number {
  return Number.isFinite(db) ? clamp((db - min) / (max - min), 0, 1) : 0;
}

/** Tick marks for the level scale, in dB. */
export const LEVEL_TICKS: readonly number[] = [6, 0, -3, -6, -12, -18, -24, -36, -48, -60];

/** The ticks with room for their number on a scale `height` px tall: 0 and the ends first, then from the top down. */
export function labelledTicks(height: number, lineHeight: number): number[] {
  const at = (db: number) => dbPos(db) * height;
  const out: number[] = [];
  for (const t of [0, LEVEL_MAX_DB, LEVEL_MIN_DB, ...LEVEL_TICKS]) {
    if (!out.includes(t) && out.every((o) => Math.abs(at(o) - at(t)) >= lineHeight)) out.push(t);
  }
  return out;
}

/** What the panel shows of the master, or null when the frame is missing or stale. */
export interface MasterReading {
  peak: StereoLevel;
  rms: StereoLevel | null;
  analysis: MasterAnalysis | null;
  loudness: LoudnessReadout | null;
}

export function readMaster(frame: MeterFrame | null, at: number, now: number): MasterReading | null {
  if (!frame || now - at > STALE_MS) return null;
  return {
    peak: frame.master,
    rms: frame.master_rms ?? null,
    analysis: frame.master_analysis ?? null,
    loudness: frame.loudness ?? null,
  };
}

/** The loudness figures since the reset (integrated, range, true peak): the last heard, once stopped. */
export function sinceReset(m: MasterReading | null, kept: LoudnessReadout | null): Pick<LoudnessReadout, "integrated" | "range" | "true_peak"> {
  const l = m?.loudness ?? kept;
  return { integrated: l?.integrated ?? null, range: l?.range ?? null, true_peak: l?.true_peak ?? null };
}

/** A loudness range as text: "7.4", or "—" when there is none. */
export const fmtLu = (lu: number | null | undefined): string => (lu == null || !Number.isFinite(lu) ? NO_DATA : lu.toFixed(1));

/** A dB figure as fixed text: "-6.0", "+0.4", "-inf", or "—" when there is no figure. */
export function fmtDb(db: number | null | undefined, digits = 1): string {
  if (db === null || db === undefined || Number.isNaN(db)) return NO_DATA;
  if (!Number.isFinite(db) || db <= -120) return "-inf";
  const s = db.toFixed(digits);
  if (Number(s) === 0) return (0).toFixed(digits);
  return db > 0 ? `+${s}` : s;
}

/** A linear level as dB text. */
export const fmtLevel = (x: number | null | undefined): string => (x === null || x === undefined ? NO_DATA : fmtDb(toDb(x)));

/** LUFS readout; "—" when absent (no loudness data, or below the gate). */
export const fmtLufs = (v: number | null | undefined): string => fmtDb(v);

/** The loudness slots, in display order. */
export const LOUDNESS_SLOTS: readonly { key: keyof LoudnessReadout; label: string; unit: string; title: string }[] = [
  { key: "momentary", label: "Momentary", unit: "LUFS", title: "Momentary loudness (400 ms)" },
  { key: "short_term", label: "Short-term", unit: "LUFS", title: "Short-term loudness (3 s)" },
  { key: "integrated", label: "Integrated", unit: "LUFS", title: "Integrated loudness since reset" },
  { key: "true_peak", label: "True peak", unit: "dBTP", title: "True peak (oversampled)" },
];

/** Correlation -1..+1 → 0..1 across the meter (0.5 = unrelated); 0.5 when unknown. */
export function correlationPos(c: number | null | undefined): number {
  if (c === null || c === undefined || !Number.isFinite(c)) return 0.5;
  return (clamp(c, -1, 1) + 1) / 2;
}

/** Correlation as text: "+0.98", "-0.40", "—". */
export function fmtCorrelation(c: number | null | undefined): string {
  if (c === null || c === undefined || !Number.isFinite(c)) return NO_DATA;
  const s = clamp(c, -1, 1).toFixed(2);
  return Number(s) > 0 ? `+${s}` : Number(s) === 0 ? "0.00" : s;
}

/** Balance -1..+1 as "C", "L 12", "R 40". */
export function fmtBalance(b: number | null | undefined): string {
  if (b === null || b === undefined || !Number.isFinite(b)) return NO_DATA;
  const v = Math.round(clamp(b, -1, 1) * 100);
  return v === 0 ? "C" : v < 0 ? `L ${-v}` : `R ${v}`;
}

/** Width 0..1 as a percentage. */
export const fmtWidth = (w: number | null | undefined): string =>
  w === null || w === undefined || !Number.isFinite(w) ? NO_DATA : `${Math.round(clamp(w, 0, 1) * 100)}%`;

/** Band levels (linear) → bar heights 0..1 on the spectrum's dB range. */
export function spectrumHeights(bands: readonly number[] | null | undefined, count: number): number[] {
  return Array.from({ length: count }, (_, i) => dbPos(toDb(bands?.[i] ?? 0), SPECTRUM_MIN_DB, SPECTRUM_MAX_DB));
}

/** A band's centre as a short label: "31.5", "100", "1k", "12.5k". */
export function bandLabel(hz: number): string {
  if (hz >= 1000) {
    const k = hz / 1000;
    return `${Number.isInteger(k) ? k : k.toFixed(1)}k`;
  }
  return String(hz);
}

/** Bands that get a label under the spectrum (the rest only a bar). */
export const LABELLED_BANDS: ReadonlySet<number> = new Set([31.5, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]);

/**
 * Bar ballistics in dB: instant rise, a steady fall of `fallDbPerS` (so the bars do not flicker
 * between the ~20 frames a second the socket sends).
 */
export function fall(prevDb: number, nextDb: number, dtS: number, fallDbPerS = 24): number {
  if (!(nextDb < prevDb)) return nextDb;
  const fell = prevDb - fallDbPerS * dtS;
  return Math.max(nextDb, fell);
}

/** Highest peak per channel since reset, and whether the master went over 0 dBFS. */
export interface ClipHold {
  max: StereoLevel;
  clipped: [boolean, boolean];
}

export const emptyHold = (): ClipHold => ({ max: [0, 0], clipped: [false, false] });

/** Folds a frame's peaks into the hold. Returns a new hold, or the same one if nothing changed. */
export function holdPeaks(hold: ClipHold, peak: StereoLevel): ClipHold {
  const max: StereoLevel = [Math.max(hold.max[0], peak[0]), Math.max(hold.max[1], peak[1])];
  const clipped: [boolean, boolean] = [hold.clipped[0] || peak[0] > 1, hold.clipped[1] || peak[1] > 1];
  const same = max[0] === hold.max[0] && max[1] === hold.max[1] && clipped[0] === hold.clipped[0] && clipped[1] === hold.clipped[1];
  return same ? hold : { max, clipped };
}
