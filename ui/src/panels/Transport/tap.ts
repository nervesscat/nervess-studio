// Tap tempo and small parsing helpers for the transport bar. Pure.

import { decimalPoint } from "../../components/scale";

/** Taps further apart than this start a new count. */
export const TAP_RESET_MS = 2000;
const MAX_TAPS = 8;

/** Keeps the taps that belong to the current count (newest last). */
export function pushTap(taps: readonly number[], now: number): number[] {
  const last = taps[taps.length - 1];
  const kept = last !== undefined && now - last <= TAP_RESET_MS ? [...taps, now] : [now];
  return kept.slice(-MAX_TAPS);
}

/** The tempo the taps give (average interval), to 0.1 bpm in 20..999; null under two taps. */
export function tapBpm(taps: readonly number[]): number | null {
  if (taps.length < 2) return null;
  const span = taps[taps.length - 1] - taps[0];
  if (span <= 0) return null;
  const bpm = (60000 * (taps.length - 1)) / span;
  return Math.min(999, Math.max(20, Math.round(bpm * 10) / 10));
}

/** "128", "128.5", "128,5", "128 bpm" → the tempo; null when not a tempo in range. */
export function parseTempo(text: string): number | null {
  const n = parseFloat(decimalPoint(text.replace(/bpm/i, "").trim()));
  return Number.isFinite(n) && n >= 20 && n <= 999 ? n : null;
}

export const DENOMINATORS = [1, 2, 4, 8, 16, 32];

/** "7/8" → [7, 8]; null when not a valid time signature. */
export function parseTimeSig(text: string): [number, number] | null {
  const m = /^\s*(\d{1,2})\s*\/\s*(\d{1,2})\s*$/.exec(text);
  if (!m) return null;
  const num = Number(m[1]);
  const den = Number(m[2]);
  return num >= 1 && num <= 32 && DENOMINATORS.includes(den) ? [num, den] : null;
}
