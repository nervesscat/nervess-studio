// The scissors, glue and mute tools' maths: where a slice line crosses notes, cutting a note in
// two, the notes a drag passes over, and joining a note with the next one. Pure, for tests.

import type { Id, Note, NoteSpec } from "../../api/types";
import { hitNote, MIN_LENGTH, RULER_H, snapRound, type View } from "./geometry";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;

/** A line in beat / pitch space; `q` is the continuous pitch (row `p` spans `p - 1 < q <= p`). */
export interface Line {
  b0: number;
  q0: number;
  b1: number;
  q1: number;
}

/** The continuous pitch (the continuous row in a folded view) at canvas `y` (`yToPitch` is its ceiling). */
export const yToQ = (y: number, v: View): number => v.topPitch - (y - RULER_H) / v.keyH;

/**
 * The beat where the line crosses note `n`'s row (at the row's centre when the line spans it,
 * else the middle of the part inside the row), or null when the line misses the note. A line
 * along the row cuts where it starts (or where it enters the note). `row` is the note's row in
 * the line's space: its pitch, or its folded row (`rowOfPitch`) when the view is folded.
 */
export function crossingBeat(n: Note, l: Line, row: number = n.pitch): number | null {
  const end = n.start + n.length;
  const dq = l.q1 - l.q0;
  if (Math.abs(dq) < 1e-9) {
    if (l.q0 <= row - 1 || l.q0 > row) return null;
    if (Math.max(l.b0, l.b1) < n.start || Math.min(l.b0, l.b1) > end) return null;
    return Math.min(end, Math.max(n.start, l.b0));
  }
  const ta = (row - 1 - l.q0) / dq;
  const tb = (row - l.q0) / dq;
  const t0 = Math.max(0, Math.min(ta, tb));
  const t1 = Math.min(1, Math.max(ta, tb));
  if (t0 > t1) return null;
  const tc = (row - 0.5 - l.q0) / dq;
  const t = tc >= t0 && tc <= t1 ? tc : (t0 + t1) / 2;
  const b = l.b0 + (l.b1 - l.b0) * t;
  return b >= n.start - 1e-9 && b <= end + 1e-9 ? b : null;
}

/** A cut: the note's new (shorter) self and the piece after the cut. */
export interface Cut {
  update: Note;
  add: NoteSpec;
  /** The cut note was muted: so is its new piece (NoteSpec has no `muted`). */
  muted: boolean;
}

/** Cuts `n` at `beat` (snapped to `grid` when > 0); null when that is not strictly inside it. */
export function sliceNote(n: Note, beat: number, grid: number, bar = 0): Cut | null {
  const at = tidy(snapRound(beat, grid, bar));
  const end = n.start + n.length;
  if (at < n.start + MIN_LENGTH - 1e-9 || at > end - MIN_LENGTH + 1e-9) return null;
  return {
    update: { ...n, length: tidy(at - n.start) },
    add: { pitch: n.pitch, start: at, length: tidy(end - at), velocity: n.velocity },
    muted: !!n.muted,
  };
}

/** Every note the line crosses, cut at the crossing beat (snapped); `rowOf` maps a pitch to its row. */
export function sliceAlong(notes: readonly Note[], l: Line, grid: number, rowOf: (pitch: number) => number = (p) => p, bar = 0): Cut[] {
  const out: Cut[] = [];
  for (const n of notes) {
    const b = crossingBeat(n, l, rowOf(n.pitch));
    if (b === null) continue;
    const cut = sliceNote(n, b, grid, bar);
    if (cut) out.push(cut);
  }
  return out;
}

/**
 * The commands for some cuts: one `update_note` per cut note, then one `add_notes` for the
 * pieces (in that order, so `add_notes`' created ids line up with `cuts`).
 */
export function cutCommands(clip: Id, cuts: readonly Cut[]): { type: string; [k: string]: unknown }[] {
  if (!cuts.length) return [];
  return [
    ...cuts.map((c) => ({ type: "update_note", clip, note: c.update.id, length: c.update.length })),
    { type: "add_notes", clip, notes: cuts.map((c) => c.add) },
  ];
}

/**
 * The notes under the pointer anywhere on the segment from (x0, y0) to (x1, y1), in canvas
 * pixels, sampled every couple of pixels so a fast drag misses none. In the order met.
 */
export function notesAlong(notes: readonly Note[], x0: number, y0: number, x1: number, y1: number, v: View): Note[] {
  const steps = Math.max(1, Math.ceil(Math.hypot(x1 - x0, y1 - y0) / 2));
  const seen = new Set<Id>();
  const out: Note[] = [];
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    const hit = hitNote(notes, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, v);
    if (hit && !seen.has(hit.note.id)) {
      seen.add(hit.note.id);
      out.push(hit.note);
    }
  }
  return out;
}

/** The next note of `n`'s pitch that starts inside it or right at its end (the nearest one). */
export function nextTouching(notes: readonly Note[], n: Note): Note | null {
  const end = n.start + n.length;
  let best: Note | null = null;
  for (const m of notes) {
    if (m.id === n.id || m.pitch !== n.pitch || m.start < n.start - 1e-9 || m.start > end + 1e-9) continue;
    if (m.start === n.start && m.id < n.id) continue;
    if (!best || m.start < best.start) best = m;
  }
  return best;
}

/** Splits notes into the ones to mute and the ones to unmute: each one toggles. */
export function toggleMuted(notes: readonly Note[]): { mute: Id[]; unmute: Id[] } {
  return {
    mute: notes.filter((n) => !n.muted).map((n) => n.id),
    unmute: notes.filter((n) => n.muted).map((n) => n.id),
  };
}

/** The `set_notes_muted` commands for a toggle (at most two, for one run: one undo step). */
export function muteCommands(clip: Id, t: { mute: Id[]; unmute: Id[] }): { type: string; [k: string]: unknown }[] {
  const out: { type: string; [k: string]: unknown }[] = [];
  if (t.mute.length) out.push({ type: "set_notes_muted", clip, notes: t.mute, muted: true });
  if (t.unmute.length) out.push({ type: "set_notes_muted", clip, notes: t.unmute, muted: false });
  return out;
}
