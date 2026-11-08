// Ctrl+L in the piano roll: loop the transport over the selected notes (or the whole clip),
// widened to the grid. Pure: song-time spans from clip-time notes.

import type { Note } from "../../api/types";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;

/**
 * The loop region (song beats) for `notes` in a clip starting at `clipStart`: from the first
 * start down to the grid to the last end up to it, at least one grid step long. With no notes,
 * the whole clip.
 */
export function loopSpan(notes: readonly Note[], clipStart: number, clipLength: number, grid: number): [number, number] {
  if (!notes.length) return [tidy(clipStart), tidy(clipStart + clipLength)];
  const g = grid > 0 ? grid : 1 / 4;
  const s = Math.min(...notes.map((n) => n.start));
  const e = Math.max(...notes.map((n) => n.start + n.length));
  const lo = Math.floor(s / g + 1e-9) * g;
  const hi = Math.max(lo + g, Math.ceil(e / g - 1e-9) * g);
  return [tidy(clipStart + lo), tidy(clipStart + hi)];
}

/** What Ctrl+L sets: the span, or no loop when the transport already loops exactly it. */
export function toggleLoop(current: readonly [number, number] | null | undefined, span: [number, number]): [number, number] | null {
  return current && Math.abs(current[0] - span[0]) < 1e-6 && Math.abs(current[1] - span[1]) < 1e-6 ? null : span;
}
