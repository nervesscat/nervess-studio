// A track's delay: how many milliseconds it plays later (or, with a minus, earlier) than the song.

import { decimalPoint } from "../components/scale";

/** As far as a track can be moved either way (studio-core, `MAX_TRACK_DELAY_MS`). */
export const MAX_DELAY_MS = 100;

/** "+12 ms", "−3.5 ms", "0 ms". */
export function formatDelay(ms: number): string {
  const n = Math.round(Math.abs(ms) * 10) / 10;
  return `${n === 0 ? "" : ms > 0 ? "+" : "−"}${n} ms`;
}

/** Reads a typed delay ("12", "-3,5 ms"); null when it is no number. What is too far stops at the end. */
export function parseDelay(text: string): number | null {
  const m = /^\s*([+\-−]?)\s*(\d+(?:\.\d+)?|\.\d+)\s*(?:ms)?\s*$/i.exec(decimalPoint(text.trim()));
  if (!m) return null;
  const ms = Math.min(MAX_DELAY_MS, Number(m[2]));
  return m[1] === "-" || m[1] === "−" ? -ms || 0 : ms;
}
