// Pure maths for the Quantise dialog: strength, swing, a capture window (only notes near a
// grid line move, so applying it again with strength < 100 % pulls them in further: an
// "iterative" quantise), and what moves (starts, ends, both, or starts with a fixed length).
// geometry.quantise stays the quick one behind the Q key.

import type { Note } from "../../api/types";
import { MIN_LENGTH, swingRound } from "./geometry";

const tidy = (b: number): number => Math.round(b * 1e6) / 1e6;
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** What the quantise moves. */
export type QuantizeMove = "starts" | "ends" | "both" | "fixed";

export const QUANTIZE_MOVES: readonly { value: QuantizeMove; label: string }[] = [
  { value: "starts", label: "Starts" },
  { value: "both", label: "Starts + ends" },
  { value: "ends", label: "Ends only" },
  { value: "fixed", label: "Starts + fixed length" },
];

export interface QuantizeSettings {
  /** Grid step in beats (> 0). */
  grid: number;
  /** 0..1: how far a captured start or end moves toward its grid line. */
  strength: number;
  /** 0..0.75: every off-beat grid line sits this fraction of a step late. */
  swing: number;
  move: QuantizeMove;
  /**
   * 0..1: only a start or end within `window` of a grid step of its grid line moves (1 = all).
   * Notes far off the grid (deliberate pushes, flams) keep their place.
   */
  window: number;
  /** The bar the grid is counted in (beats). */
  bar?: number;
  /** Every note's length with `move: "fixed"`, in beats. */
  fixedLength: number;
  /** Ends never pull a note shorter than this (beats). */
  minLength?: number;
}

export const DEFAULT_QUANTIZE: Omit<QuantizeSettings, "grid"> = {
  strength: 1,
  swing: 0,
  move: "starts",
  window: 1,
  fixedLength: 0.25,
};

/** `beat` moved `strength` of the way to its (swung) grid line, if within the window. */
function pull(beat: number, s: QuantizeSettings, strength: number, swing: number, window: number): number {
  const line = swingRound(beat, s.grid, swing, s.bar);
  if (window < 1 && Math.abs(line - beat) > window * s.grid + 1e-9) return beat;
  return tidy(beat + (line - beat) * strength);
}

/**
 * The notes the settings change, quantised (same ids); notes that would stay put are left out.
 * Starts never go before beat 0; quantised ends never make a note shorter than `minLength`
 * (default: the shortest drawable note), and an end that would land on or before its start goes
 * to the next grid line instead.
 */
export function quantizeNotes(notes: readonly Note[], s: QuantizeSettings): Note[] {
  if (!(s.grid > 0)) return [];
  const strength = clamp(s.strength, 0, 1);
  const swing = clamp(s.swing, 0, 0.75);
  const window = clamp(s.window, 0, 1);
  const minLength = Math.max(MIN_LENGTH, s.minLength ?? MIN_LENGTH);
  const moveStart = s.move !== "ends";
  const out: Note[] = [];
  for (const n of notes) {
    const start = moveStart ? Math.max(0, pull(n.start, s, strength, swing, window)) : n.start;
    let length = n.length;
    if (s.move === "fixed") {
      length = Math.max(minLength, s.fixedLength);
    } else if (s.move === "ends" || s.move === "both") {
      const end = n.start + n.length;
      let line = swingRound(end, s.grid, swing);
      const captured = window >= 1 || Math.abs(line - end) <= window * s.grid + 1e-9;
      if (captured) {
        // An end that would swallow the note goes to the first grid line after the new start.
        if (line <= start + 1e-9) line = swingRound(start + s.grid, s.grid, swing);
        if (line <= start + 1e-9) line = start + s.grid;
        length = tidy(end + (line - end) * strength - start);
      } else {
        length = tidy(end - start);
      }
      length = Math.max(minLength, length);
    }
    length = tidy(length);
    if (Math.abs(start - n.start) > 1e-9 || Math.abs(length - n.length) > 1e-9) out.push({ ...n, start, length });
  }
  return out;
}
