// Time edits inside a clip, for the piano roll's Time submenu: repeat a pattern to the clip's
// end, and open or close a gap at the cursor. Pure: notes to update, remove and add.

import type { Id, Note, NoteSpec } from "../../api/types";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;
const spec = (n: Note): NoteSpec => ({ pitch: n.pitch, start: n.start, length: n.length, velocity: n.velocity });

export interface TimeEdit {
  update: Note[];
  remove: Id[];
  add: NoteSpec[];
}

/**
 * Copies of `pattern` one after another up to `clipLength`: each copy `period` beats after the
 * last (the pattern's span rounded up to the grid). Copies that would start past the end are
 * left out; the last one's notes are cut to the clip's end.
 */
export function repeatToFill(pattern: readonly Note[], clipLength: number, grid: number): NoteSpec[] {
  if (!pattern.length) return [];
  const s = Math.min(...pattern.map((n) => n.start));
  const e = Math.max(...pattern.map((n) => n.start + n.length));
  const g = grid > 0 ? grid : 0;
  const lo = g ? Math.floor(s / g + 1e-9) * g : s;
  const period = Math.max(g || 1 / 64, g ? Math.ceil((e - lo) / g - 1e-9) * g : e - s);
  const out: NoteSpec[] = [];
  for (let k = 1; ; k++) {
    const shift = k * period;
    if (lo + shift >= clipLength - 1e-9) break;
    for (const n of pattern) {
      const start = tidy(n.start + shift);
      if (start >= clipLength - 1e-9) continue;
      out.push({ ...spec(n), start, length: tidy(Math.min(n.length, clipLength - start)) });
    }
    if (k > 4096) break;
  }
  return out;
}

/** Everything starting at or after `at` moves `beats` later (notes across `at` stay). */
export function insertSpace(notes: readonly Note[], at: number, beats: number): TimeEdit {
  return { update: notes.filter((n) => n.start >= at - 1e-9).map((n) => ({ ...n, start: tidy(n.start + beats) })), remove: [], add: [] };
}

/**
 * `at..at+beats` is cut out: notes starting inside go, later ones move `beats` earlier, and a
 * note across `at` ends there.
 */
export function removeSpace(notes: readonly Note[], at: number, beats: number): TimeEdit {
  const end = at + beats;
  const out: TimeEdit = { update: [], remove: [], add: [] };
  for (const n of notes) {
    if (n.start >= at - 1e-9 && n.start < end - 1e-9) out.remove.push(n.id);
    else if (n.start >= end - 1e-9) out.update.push({ ...n, start: tidy(n.start - beats) });
    else if (n.start + n.length > at + 1e-9) out.update.push({ ...n, length: tidy(at - n.start) });
  }
  return out;
}
