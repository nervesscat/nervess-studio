// The paint tool: a drag stamps a note (or the chord stamp) of the last-used length at every
// step the pointer passes, at the pointer's pitch when it got there. Pure, for tests.

import type { Note } from "../../api/types";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;

/** One paint drag: the stamps so far, by step index from the first stamp. */
export interface Stroke {
  /** Beat of step 0 (the first stamp). */
  origin: number;
  /** Beats between stamps. */
  spacing: number;
  length: number;
  velocity: number;
  /** The step the pointer was last on. */
  last: number;
  /** Steps already stamped. */
  taken: Set<number>;
  notes: Note[];
  /** The next draft id (counts down, below zero). */
  nextId: number;
}

/**
 * Beats between stamps: the grid step, or the note's length rounded up to whole grid steps when
 * that is longer, so painted notes of one pitch never overlap (the length itself with snap off).
 */
export function paintSpacing(grid: number, length: number): number {
  if (!(grid > 0)) return Math.max(length, 1 / 64);
  return Math.max(grid, Math.ceil(length / grid - 1e-9) * grid);
}

/** The step a beat falls on (steps start at `origin`). */
export const stepOf = (beat: number, origin: number, spacing: number): number => Math.floor((beat - origin) / spacing + 1e-9);

/** The steps after `from` up to and including `to`, in the direction of travel. */
export function stepsBetween(from: number, to: number): number[] {
  const out: number[] = [];
  if (to > from) for (let k = from + 1; k <= to; k++) out.push(k);
  else for (let k = from - 1; k >= to; k--) out.push(k);
  return out;
}

function stamp(s: Stroke, k: number, pitches: readonly number[]) {
  const start = tidy(s.origin + k * s.spacing);
  if (start < -1e-9 || s.taken.has(k)) return;
  s.taken.add(k);
  for (const pitch of pitches) s.notes.push({ id: s.nextId--, pitch, start: Math.max(0, start), length: s.length, velocity: s.velocity });
}

/** A new stroke with its first stamp at `origin` (already snapped). */
export function startStroke(origin: number, spacing: number, pitches: readonly number[], length: number, velocity: number, firstId = -1): Stroke {
  const s: Stroke = { origin, spacing, length, velocity, last: 0, taken: new Set(), notes: [], nextId: firstId };
  stamp(s, 0, pitches);
  return s;
}

/**
 * The pointer moved to `beat` at the chord `pitches`: stamps every step between the last one
 * and this one (a fast drag skips none). Returns whether any note was added; mutates `s`.
 */
export function extendStroke(s: Stroke, beat: number, pitches: readonly number[]): boolean {
  const k = stepOf(beat, s.origin, s.spacing);
  if (k === s.last) return false;
  const before = s.notes.length;
  for (const step of stepsBetween(s.last, k)) stamp(s, step, pitches);
  s.last = k;
  return s.notes.length > before;
}

/** The stamped notes, less any that would land on an existing note of the same pitch and start. */
export function paintedNotes(s: Stroke, existing: readonly Note[]): Note[] {
  const at = new Set(existing.map((n) => `${n.pitch}@${tidy(n.start)}`));
  return s.notes.filter((n) => !at.has(`${n.pitch}@${tidy(n.start)}`));
}
