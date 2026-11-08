// Keyboard note editing in the piano roll: length and velocity steps, a fine nudge, and walking
// the selection note by note. Pure functions over notes.

import type { Id, Note } from "../../api/types";
import { MIN_LENGTH } from "./geometry";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;

/** Lengths changed by `delta` beats, never under the shortest note (or `step` when shrinking from above it). */
export function stepLength(notes: readonly Note[], delta: number, step: number): Note[] {
  return notes.map((n) => {
    const floor = delta < 0 && n.length > step + 1e-9 ? step : MIN_LENGTH;
    return { ...n, length: tidy(Math.max(floor, n.length + delta)) };
  });
}

/** Velocities moved by `delta` (0..1), kept in 0.01..1 and rounded to a percent. */
export const stepVelocity = (notes: readonly Note[], delta: number): Note[] =>
  notes.map((n) => ({ ...n, velocity: Math.round(Math.min(1, Math.max(0.01, n.velocity + delta)) * 100) / 100 }));

/** Notes in time order, then pitch. */
const ordered = (notes: readonly Note[]) => [...notes].sort((a, b) => a.start - b.start || a.pitch - b.pitch || a.id - b.id);

/**
 * The note after (dir 1) or before (dir -1) the selection in time order: after its last note,
 * before its first. With nothing selected, the first (or last) note. Wraps around.
 */
export function walkSelection(notes: readonly Note[], selected: ReadonlySet<Id>, dir: 1 | -1): Id | null {
  const list = ordered(notes);
  if (!list.length) return null;
  const idx = list.map((n, i) => (selected.has(n.id) ? i : -1)).filter((i) => i >= 0);
  if (!idx.length) return (dir > 0 ? list[0] : list[list.length - 1]).id;
  const at = dir > 0 ? idx[idx.length - 1] + 1 : idx[0] - 1;
  return list[(at + list.length) % list.length].id;
}
