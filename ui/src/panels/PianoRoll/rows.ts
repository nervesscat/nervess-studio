// The piano roll's row mapping for its folded views. Unfolded, row = pitch (0..127). Folded,
// only some pitches have rows: row 0 is the lowest shown pitch, at the bottom, and the highest is
// at the top, so `View.topPitch` is then a row number and the linear maths carries over.

import type { Note } from "../../api/types";
import { DRUM_KIT } from "./drummap";

export interface RowMap {
  /** The pitches with a row, ascending: `pitches[row]`. */
  readonly pitches: readonly number[];
  /** Row of each shown pitch. */
  readonly index: ReadonlyMap<number, number>;
}

/** The rows of these pitches (deduplicated, sorted, kept to 0..127). */
export function rowMap(pitches: Iterable<number>): RowMap {
  const list = [...new Set([...pitches].map(Math.round))].filter((p) => p >= 0 && p <= 127).sort((a, b) => a - b);
  return { pitches: list, index: new Map(list.map((p, i) => [p, i])) };
}

/** Fold: the pitches the notes use; an empty clip shows C4 so there is a row to draw on. */
export const foldRows = (pitches: Iterable<number>): RowMap => {
  const m = rowMap(pitches);
  return m.pitches.length ? m : rowMap([60]);
};

/** Drum map: the kit's common pieces plus every pitch the notes use. */
export const drumRows = (pitches: Iterable<number>): RowMap => rowMap([...DRUM_KIT, ...pitches]);

/** The row of `pitch`, or NaN when it has none. */
export const rowOf = (m: RowMap, pitch: number): number => m.index.get(pitch) ?? NaN;

/** The pitch of the row nearest `row` (rows outside the map clamp to its ends). */
export const pitchAtRow = (m: RowMap, row: number): number =>
  m.pitches[Math.min(m.pitches.length - 1, Math.max(0, Math.round(row)))] ?? 60;

/** Same rows (by content), for keeping a memoised map when nothing changed. */
export const sameRows = (a: RowMap | null | undefined, b: RowMap | null | undefined): boolean =>
  a === b || (!!a && !!b && a.pitches.length === b.pitches.length && a.pitches.every((p, i) => p === b.pitches[i]));

/**
 * Notes moved `dRow` rows (folded vertical moves step between shown rows). The whole group stops
 * at the top or bottom row together; notes on no row keep their pitch.
 */
export function shiftRows(notes: readonly Note[], dRow: number, m: RowMap): Note[] {
  const rows = notes.map((n) => rowOf(m, n.pitch)).filter((r) => !Number.isNaN(r));
  if (!rows.length || !m.pitches.length) return notes.slice();
  const d = Math.max(-Math.min(...rows), Math.min(m.pitches.length - 1 - Math.max(...rows), Math.round(dRow)));
  return notes.map((n) => {
    const r = rowOf(m, n.pitch);
    return Number.isNaN(r) ? n : { ...n, pitch: m.pitches[r + d] };
  });
}
