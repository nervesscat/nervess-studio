// Pure piano-roll maths: beat/pitch ↔ pixel, hit-testing, snapping, marquee, quantise,
// transpose and scales. Beats are relative to the clip start. No React, no canvas.

import type { Id, Note } from "../../api/types";
import { pitchAtRow, rowOf, type RowMap } from "./rows";

export const RULER_H = 20;
export const KEYS_W = 52;
export const VEL_H = 64;
/** Pixels at a note's right end that grab the resize handle (shrinks for short notes). */
export const EDGE_PX = 7;
export const MIN_PITCH = 0;
export const MAX_PITCH = 127;
/** Shortest note a gesture makes when the grid is off. */
export const MIN_LENGTH = 1 / 64;

export interface View {
  /** Pixels per beat. */
  beatPx: number;
  /** Pixels per semitone row. */
  keyH: number;
  /** Beat at the grid's left edge. */
  scrollBeat: number;
  /** Pitch of the row at the grid's top edge (fractional while scrolling); folded, a row number. */
  topPitch: number;
  /** Folded views: only these pitches have rows (see rows.ts). Absent: one row per pitch. */
  rows?: RowMap | null;
  /** Drum map: notes draw as fixed-width hits at their start. */
  drums?: boolean;
  /** Canvas size in CSS pixels. */
  width: number;
  height: number;
}

/** Bottom of the note grid (the velocity lane sits below it). */
export const gridBottom = (v: View): number => v.height - VEL_H;

export const beatToX = (beat: number, v: View): number => KEYS_W + (beat - v.scrollBeat) * v.beatPx;
export const xToBeat = (x: number, v: View): number => v.scrollBeat + (x - KEYS_W) / v.beatPx;
/** The row of `pitch` (the pitch itself unfolded; NaN for a pitch a folded view hides). */
export const rowOfPitch = (pitch: number, v: View): number => (v.rows ? rowOf(v.rows, pitch) : pitch);
/** The pitch of a row. */
export const pitchOfRow = (row: number, v: View): number => (v.rows ? pitchAtRow(v.rows, row) : row);
/** The top row's number (127 unfolded). */
export const topRow = (v: View): number => (v.rows ? Math.max(0, v.rows.pitches.length - 1) : MAX_PITCH);
/** Top of the row of `pitch` (NaN for a pitch a folded view hides). */
export const pitchToY = (pitch: number, v: View): number => RULER_H + (v.topPitch - rowOfPitch(pitch, v)) * v.keyH;
/** The row under `y` (unfolded, its pitch). */
export const yToRow = (y: number, v: View): number => Math.ceil(v.topPitch - (y - RULER_H) / v.keyH);
/** The pitch of the row under `y`. */
export const yToPitch = (y: number, v: View): number => (v.rows ? pitchAtRow(v.rows, yToRow(y, v)) : yToRow(y, v));
/** Width of a drum map hit, in pixels. */
export const drumW = (v: View): number => Math.max(6, v.keyH - 1);
/** Right end of a note on screen (drum hits have a fixed width). */
export const noteEndX = (n: Note, v: View): number => (v.drums ? beatToX(n.start, v) + drumW(v) : beatToX(n.start + n.length, v));

export type Region = "ruler" | "keys" | "grid" | "velocity" | "corner";

export function regionAt(x: number, y: number, v: View): Region {
  if (y >= gridBottom(v)) return x < KEYS_W ? "corner" : "velocity";
  if (y < RULER_H) return x < KEYS_W ? "corner" : "ruler";
  return x < KEYS_W ? "keys" : "grid";
}

export interface Hit {
  note: Note;
  zone: "body" | "end";
}

/** The note under (x, y) on the grid, last-drawn first; the right end is the resize zone. */
export function hitNote(notes: readonly Note[], x: number, y: number, v: View): Hit | null {
  const pitch = yToPitch(y, v);
  for (let i = notes.length - 1; i >= 0; i--) {
    const n = notes[i];
    if (n.pitch !== pitch) continue;
    const x0 = beatToX(n.start, v);
    const x1 = noteEndX(n, v);
    if (x < x0 || x > x1) continue;
    if (v.drums) return { note: n, zone: "body" };
    const edge = Math.min(EDGE_PX, (x1 - x0) / 3);
    return { note: n, zone: x >= x1 - edge ? "end" : "body" };
  }
  return null;
}

/** The note whose velocity bar is under `x` (bars sit at note starts), selected ones first. */
export function hitVelocity(notes: readonly Note[], x: number, v: View, selected: ReadonlySet<Id>): Note | null {
  let best: Note | null = null;
  let bestD = Infinity;
  for (const n of notes) {
    const d = Math.abs(x - (beatToX(n.start, v) + 2));
    const score = d - (selected.has(n.id) ? 0.5 : 0);
    if (d <= 6 && score < bestD) {
      best = n;
      bestD = score;
    }
  }
  return best;
}

/** Velocity 0..1 for a y inside the velocity lane. */
export function yToVelocity(y: number, v: View): number {
  const top = gridBottom(v) + 6;
  const h = VEL_H - 10;
  return Math.min(1, Math.max(0, 1 - (y - top) / h));
}

// ---- Snapping ------------------------------------------------------------------------------

export interface SnapOption {
  label: string;
  /** Grid step in beats (quarter notes); 0 = off; -1 = a bar (from the time signature). */
  beats: number;
}

export const SNAPS: readonly SnapOption[] = [
  { label: "Bar", beats: -1 },
  { label: "1/2", beats: 2 },
  { label: "1/4", beats: 1 },
  { label: "1/8", beats: 0.5 },
  { label: "1/16", beats: 0.25 },
  { label: "1/32", beats: 0.125 },
  { label: "1/4T", beats: 2 / 3 },
  { label: "1/8T", beats: 1 / 3 },
  { label: "1/16T", beats: 1 / 6 },
  { label: "Off", beats: 0 },
];

/** Beats per bar for a time signature. */
export const barBeats = ([num, den]: readonly [number, number]): number => (num * 4) / den;

/** The grid step in beats for a snap option (0 = off). */
export const gridOf = (snap: number, ts: readonly [number, number]): number => (snap < 0 ? barBeats(ts) : snap);

/** A length as the clip's Length field shows it: "2 bars", or "1:2.5" for a bar and two and a half beats. */
export function barsText(beats: number, bar: number): string {
  const bars = Math.floor(beats / bar + 1e-9);
  const rest = Math.round((beats - bars * bar) * 100) / 100;
  return rest ? `${bars}:${rest}` : `${bars} bar${bars === 1 ? "" : "s"}`;
}

/** A typed length in beats: bars when nothing else is said ("4", "4 bars"), "1:2.5", or "6 beats"; else NaN. */
export function parseBars(text: string, bar: number): number {
  const m = /^(\d*\.?\d+)\s*(?::\s*(\d*\.?\d+)|(b(?:ars?)?)|(beats?))?$/i.exec(text.trim());
  if (!m) return NaN;
  return m[4] ? Number(m[1]) : Number(m[1]) * bar + Number(m[2] ?? 0);
}

const tidy = (b: number): number => Math.round(b * 1e6) / 1e6;

/** Whether a bar ends between two lines of `grid`, as 7/8 does in quarters. */
const splits = (grid: number, bar: number): boolean => bar > grid && Math.abs(bar / grid - Math.round(bar / grid)) > 1e-6;
/** The beat the grid around `beat` is counted from: the bar's start where the bar splits it, else 0. */
const gridFrom = (beat: number, grid: number, bar: number): number => (splits(grid, bar) ? Math.floor(beat / bar + 1e-9) * bar : 0);

/** The nearest grid line to `beat`, and the one at or before it; with the `bar`, the lines as drawn, bar by bar. */
export function snapRound(beat: number, grid: number, bar = 0): number {
  if (!(grid > 0)) return beat;
  const from = gridFrom(beat, grid, bar);
  const line = from + Math.round((beat - from) / grid) * grid;
  return tidy(splits(grid, bar) && Math.abs(from + bar - beat) < Math.abs(line - beat) ? from + bar : line);
}
export function snapFloor(beat: number, grid: number, bar = 0): number {
  if (!(grid > 0)) return beat;
  const from = gridFrom(beat, grid, bar);
  return tidy(from + Math.floor((beat - from) / grid + 1e-9) * grid);
}

// ---- Selection and edits ---------------------------------------------------------------------

export interface Rect {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

/** Ids of the notes a marquee (pixel rectangle, any corner order) touches. */
export function notesInRect(notes: readonly Note[], r: Rect, v: View): Id[] {
  const [l, rt] = [Math.min(r.x0, r.x1), Math.max(r.x0, r.x1)];
  const [t, b] = [Math.min(r.y0, r.y1), Math.max(r.y0, r.y1)];
  return notes
    .filter((n) => {
      const x0 = beatToX(n.start, v);
      const x1 = noteEndX(n, v);
      const y0 = pitchToY(n.pitch, v);
      return x1 >= l && x0 <= rt && y0 + v.keyH >= t && y0 <= b;
    })
    .map((n) => n.id);
}

export const clampPitch = (p: number): number => Math.min(MAX_PITCH, Math.max(MIN_PITCH, Math.round(p)));

/**
 * The pitch change that moves every note in `notes` by `delta` without any leaving 0..127:
 * the whole group stops at the edge together, keeping its chord shape.
 */
export function clampTranspose(notes: readonly Note[], delta: number): number {
  if (!notes.length) return 0;
  const lo = Math.min(...notes.map((n) => n.pitch));
  const hi = Math.max(...notes.map((n) => n.pitch));
  return Math.max(MIN_PITCH - lo, Math.min(MAX_PITCH - hi, Math.round(delta)));
}

/** The time change that keeps every note at or after beat 0. */
export function clampShift(notes: readonly Note[], delta: number): number {
  if (!notes.length) return 0;
  return Math.max(-Math.min(...notes.map((n) => n.start)), delta);
}

export interface QuantiseOptions {
  /** 0..1: how far each note moves toward its grid line (1 = all the way). */
  strength?: number;
  /** 0..0.75: every off-beat grid step sits this fraction of a step late. */
  swing?: number;
  /** The bar the grid is counted in (beats). */
  bar?: number;
}

/** The nearest grid line to `beat`, with every odd step pushed late by `swing` of a step. */
export function swingRound(beat: number, grid: number, swing = 0, bar = 0): number {
  if (grid <= 0) return beat;
  if (swing <= 0) return snapRound(beat, grid, bar);
  const from = gridFrom(beat, grid, bar);
  const pair = from + Math.floor((beat - from) / (2 * grid) + 1e-9) * 2 * grid;
  const lines = [pair, pair + grid * (1 + swing), pair + 2 * grid];
  return tidy(lines.reduce((best, l) => (Math.abs(l - beat) < Math.abs(best - beat) ? l : best)));
}

/**
 * Notes with starts (and, if asked, ends) moved `strength` of the way to the (swung) grid;
 * only the ones that change.
 */
export function quantise(notes: readonly Note[], grid: number, ends = false, opts: QuantiseOptions = {}): Note[] {
  if (grid <= 0) return [];
  const strength = Math.min(1, Math.max(0, opts.strength ?? 1));
  const swing = Math.min(0.75, Math.max(0, opts.swing ?? 0));
  const toward = (b: number) => tidy(b + (swingRound(b, grid, swing, opts.bar) - b) * strength);
  const out: Note[] = [];
  for (const n of notes) {
    const start = Math.max(0, toward(n.start));
    const end = ends ? toward(n.start + n.length) : start + n.length;
    const length = ends ? Math.max(strength >= 1 ? grid : MIN_LENGTH, tidy(end - start)) : n.length;
    if (start !== n.start || length !== n.length) out.push({ ...n, start, length });
  }
  return out;
}

/** End of the last note (0 for none). */
/**
 * Whether the studio's notes have caught up with a held edit preview: every previewed note that
 * still exists has the previewed pitch, start, length and velocity. A project that arrives for an
 * earlier edit has not, and dropping the preview then would show (and edit) stale notes. Notes
 * still being added (negative ids) do not hold the preview.
 */
export function overlayCaughtUp(overlay: ReadonlyMap<Id, Note>, notes: readonly Note[]): boolean {
  const byId = new Map(notes.map((n) => [n.id, n]));
  const near = (a: number, b: number) => Math.abs(a - b) < 1e-4;
  for (const o of overlay.values()) {
    if (o.id < 0) continue;
    const n = byId.get(o.id);
    if (n && !(n.pitch === o.pitch && near(n.start, o.start) && near(n.length, o.length) && near(n.velocity, o.velocity) && !!n.muted === !!o.muted)) return false;
  }
  return true;
}

export const endOf = (notes: readonly Note[]): number => notes.reduce((e, n) => Math.max(e, n.start + n.length), 0);
export const startOf = (notes: readonly Note[]): number => (notes.length ? Math.min(...notes.map((n) => n.start)) : 0);

// ---- Keys and scales -------------------------------------------------------------------------

export const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"] as const;

export const isBlackKey = (pitch: number): boolean => [1, 3, 6, 8, 10].includes(((pitch % 12) + 12) % 12);

/** "C4" for 60. */
export const pitchName = (pitch: number): string => `${NOTE_NAMES[((pitch % 12) + 12) % 12]}${Math.floor(pitch / 12) - 1}`;

/** The pitch of a typed note name ("C3", "f#4", "Bb-1") or number; NaN when it is neither. */
export function parsePitch(text: string): number {
  const t = text.trim();
  if (/^\d+$/.test(t)) return Number(t);
  const m = /^([a-g])([#♯b♭]?)\s*(-?\d+)$/i.exec(t);
  if (!m) return NaN;
  const step = { c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11 }[m[1].toLowerCase()]!;
  return step + (/[#♯]/.test(m[2]) ? 1 : m[2] ? -1 : 0) + (Number(m[3]) + 1) * 12;
}

export const SCALES: Record<string, readonly number[]> = {
  Chromatic: [],
  Major: [0, 2, 4, 5, 7, 9, 11],
  Minor: [0, 2, 3, 5, 7, 8, 10],
  Dorian: [0, 2, 3, 5, 7, 9, 10],
  Phrygian: [0, 1, 3, 5, 7, 8, 10],
  Lydian: [0, 2, 4, 6, 7, 9, 11],
  Mixolydian: [0, 2, 4, 5, 7, 9, 10],
  "Harmonic minor": [0, 2, 3, 5, 7, 8, 11],
  "Melodic minor": [0, 2, 3, 5, 7, 9, 11],
  "Major pentatonic": [0, 2, 4, 7, 9],
  "Minor pentatonic": [0, 3, 5, 7, 10],
  Blues: [0, 3, 5, 6, 7, 10],
};

/** Whether `pitch` is in `scale` on `root` (0 = C); always true for Chromatic. */
export function inScale(pitch: number, root: number, scale: string): boolean {
  const steps = SCALES[scale];
  if (!steps || steps.length === 0) return true;
  return steps.includes((((pitch - root) % 12) + 12) % 12);
}

// ---- View and commands -----------------------------------------------------------------------

/** Keeps the view inside 0..127 (or the folded rows) and at or after beat 0. */
export function clampView(v: View): View {
  const rows = Math.max(1, (gridBottom(v) - RULER_H) / v.keyH);
  const top = topRow(v);
  const lo = Math.min(rows - 1, top);
  return { ...v, topPitch: Math.min(top, Math.max(lo, v.topPitch)), scrollBeat: Math.max(0, v.scrollBeat) };
}

/** One `update_note` per note that changed, with only the fields that changed. */
export function noteUpdates(clip: Id, before: readonly Note[], after: readonly Note[]): { type: string; [k: string]: unknown }[] {
  const orig = new Map(before.map((n) => [n.id, n]));
  const out: { type: string; [k: string]: unknown }[] = [];
  for (const n of after) {
    const o = orig.get(n.id);
    if (!o) continue;
    const c: { type: string; [k: string]: unknown } = { type: "update_note", clip, note: n.id };
    let changed = false;
    for (const k of ["pitch", "start", "length", "velocity"] as const) {
      if (Math.abs(n[k] - o[k]) > 1e-9) {
        c[k] = n[k];
        changed = true;
      }
    }
    if (changed) out.push(c);
  }
  return out;
}
