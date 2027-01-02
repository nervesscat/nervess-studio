// Scale and chord tools for the piano roll: snapping to the scale, moving by scale steps,
// chords built from the scale, naming a chord, and the arpeggiate / strum / inversion functions.
// Pure functions over notes and pitches.

import type { Note } from "../../api/types";
import { MAX_PITCH, MIN_PITCH, NOTE_NAMES, SCALES } from "./geometry";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;
const pc = (p: number) => ((p % 12) + 12) % 12;
const steps = (scale: string): readonly number[] => {
  const s = SCALES[scale];
  return s && s.length ? s : [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
};

/** The scale pitch nearest `pitch` (down on a tie), inside 0..127. */
export function snapToScale(pitch: number, root: number, scale: string): number {
  const s = steps(scale);
  for (let d = 0; d < 12; d++) {
    if (pitch - d >= MIN_PITCH && s.includes(pc(pitch - d - root))) return pitch - d;
    if (pitch + d <= MAX_PITCH && s.includes(pc(pitch + d - root))) return pitch + d;
  }
  return pitch;
}

/** `pitch` moved by `n` scale steps (it snaps to the scale first). */
export function scaleStep(pitch: number, n: number, root: number, scale: string): number {
  const s = steps(scale);
  const p = snapToScale(pitch, root, scale);
  const rel = p - root;
  const oct = Math.floor(rel / 12);
  let idx = s.indexOf(pc(rel)) + n;
  const o = oct + Math.floor(idx / s.length);
  idx = ((idx % s.length) + s.length) % s.length;
  return root + o * 12 + s[idx];
}

/** Diatonic transpose: every note by `n` scale steps; null when one would leave 0..127. */
export function transposeInScale(notes: readonly Note[], n: number, root: number, scale: string): Note[] | null {
  const out = notes.map((x) => ({ ...x, pitch: scaleStep(x.pitch, n, root, scale) }));
  return out.every((x) => x.pitch >= MIN_PITCH && x.pitch <= MAX_PITCH) ? out : null;
}

/** Chord stamps that follow the scale: the triad or seventh built in thirds on the clicked degree. */
export const SCALE_CHORDS: Record<string, number> = { "Scale triad": 3, "Scale 7th": 4, "Scale 9th": 5 };

/** Stacked thirds of the scale on `pitch`'s degree ("Scale triad" on D in C major: D F A). */
export function scaleChord(pitch: number, size: number, root: number, scale: string): number[] {
  const out: number[] = [];
  for (let i = 0; i < size; i++) out.push(scaleStep(pitch, 2 * i, root, scale));
  return out.filter((p) => p >= MIN_PITCH && p <= MAX_PITCH);
}

// ---- Chord names ----------------------------------------------------------------------------

/** Interval sets (above the root, as pitch classes) and their suffixes, most common first. */
const QUALITIES: [readonly number[], string][] = [
  [[0, 4, 7], ""],
  [[0, 3, 7], "m"],
  [[0, 4, 7, 10], "7"],
  [[0, 4, 7, 11], "maj7"],
  [[0, 3, 7, 10], "m7"],
  [[0, 3, 6], "dim"],
  [[0, 4, 8], "aug"],
  [[0, 2, 7], "sus2"],
  [[0, 5, 7], "sus4"],
  [[0, 3, 6, 10], "m7♭5"],
  [[0, 3, 6, 9], "dim7"],
  [[0, 3, 7, 11], "m(maj7)"],
  [[0, 4, 7, 9], "6"],
  [[0, 3, 7, 9], "m6"],
  [[0, 4, 7, 2], "add9"],
  [[0, 3, 7, 2], "m(add9)"],
  [[0, 4, 7, 10, 2], "9"],
  [[0, 4, 7, 11, 2], "maj9"],
  [[0, 3, 7, 10, 2], "m9"],
  [[0, 5, 7, 10], "7sus4"],
  [[0, 7], "5"],
  // Thirdless sevenths and shells, as players voice them.
  [[0, 4, 10], "7"],
  [[0, 3, 10], "m7"],
  [[0, 4, 11], "maj7"],
];

const sameSet = (a: ReadonlySet<number>, b: readonly number[]) => a.size === b.length && b.every((x) => a.has(x));

/**
 * The chord the pitches spell ("Cmaj7", "Am/C"), or null when they spell none. The bass is
 * tried as the root first, so root-position names win over inversions.
 */
export function chordName(pitches: readonly number[]): string | null {
  if (pitches.length < 2) return null;
  const bass = Math.min(...pitches);
  const classes = new Set(pitches.map(pc));
  if (classes.size < 2) return null;
  const roots = [pc(bass), ...[...classes].filter((c) => c !== pc(bass))];
  for (const r of roots) {
    const rel = new Set([...classes].map((c) => pc(c - r)));
    for (const [set, suffix] of QUALITIES) {
      if (!sameSet(rel, set)) continue;
      const name = NOTE_NAMES[r] + suffix;
      return r === pc(bass) ? name : `${name}/${NOTE_NAMES[pc(bass)]}`;
    }
  }
  return null;
}

/** Notes this close together (in beats, under a 64th) are one chord: played by hand or humanised, they never start at the same instant. */
export const TOGETHER = 0.06;

/** Notes grouped by start: the chords (and single notes) in time order, each low to high. */
export function chordsOf(notes: readonly Note[]): Note[][] {
  const out: Note[][] = [];
  let from = -Infinity;
  for (const n of [...notes].sort((a, b) => a.start - b.start)) {
    if (n.start - from < TOGETHER) out[out.length - 1].push(n);
    else {
      out.push([n]);
      from = n.start;
    }
  }
  return out.map((chord) => chord.sort((a, b) => a.pitch - b.pitch));
}

/** A name for the selection: its chord when it is one, else the chords in turn ("C – Am – F"). */
export function describeChords(notes: readonly Note[], max = 6): string | null {
  if (notes.length < 2) return null;
  const whole = chordName(notes.map((n) => n.pitch));
  const groups = chordsOf(notes).filter((g) => g.length > 1);
  if (groups.length <= 1) return whole;
  // A chord played again is said once.
  const names = groups.map((g) => chordName(g.map((n) => n.pitch)) ?? "?").filter((name, i, all) => name !== all[i - 1]);
  const shown = names.slice(0, max).join(" – ");
  return names.length > max ? `${shown} …` : shown;
}

// ---- Functions ------------------------------------------------------------------------------

/** Each chord becomes a run, one `step` per note, upwards (or downwards). */
export function arpeggiate(notes: readonly Note[], step: number, down = false): Note[] {
  const out: Note[] = [];
  for (const chord of chordsOf(notes)) {
    const order = down ? [...chord].reverse() : chord;
    order.forEach((n, i) => out.push({ ...n, start: tidy(n.start + i * step), length: tidy(step) }));
  }
  return out;
}

/** Each chord's notes start `spread` beats apart, low to high, keeping their ends. */
export function strum(notes: readonly Note[], spread: number): Note[] {
  const out: Note[] = [];
  for (const chord of chordsOf(notes)) {
    chord.forEach((n, i) => {
      const dt = Math.min(i * spread, n.length * 0.5);
      out.push({ ...n, start: tidy(n.start + dt), length: tidy(n.length - dt) });
    });
  }
  return out;
}

/** Inversion: each chord's lowest note up an octave (or its highest down). Single notes stay. */
export function invert(notes: readonly Note[], up: boolean): Note[] {
  const moved = new Map<number, number>();
  for (const chord of chordsOf(notes)) {
    if (chord.length < 2) continue;
    const n = up ? chord[0] : chord[chord.length - 1];
    const p = n.pitch + (up ? 12 : -12);
    if (p >= MIN_PITCH && p <= MAX_PITCH) moved.set(n.id, p);
  }
  return notes.map((n) => (moved.has(n.id) ? { ...n, pitch: moved.get(n.id)! } : n));
}
