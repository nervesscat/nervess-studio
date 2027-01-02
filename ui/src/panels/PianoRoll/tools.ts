// Pure note functions for the piano roll's function menu and chord stamp.

import type { Clip, Id, Note, NoteSpec, Project } from "../../api/types";
import { inScale, MAX_PITCH, MIN_PITCH } from "./geometry";
import { arpeggiate, invert, SCALE_CHORDS, scaleChord, strum, TOGETHER } from "./harmony";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;
const clampPitch = (p: number) => Math.min(MAX_PITCH, Math.max(MIN_PITCH, Math.round(p)));

/** Intervals above the clicked note for the chord stamp. */
export const CHORDS: Record<string, readonly number[]> = {
  Note: [0],
  Major: [0, 4, 7],
  Minor: [0, 3, 7],
  "7": [0, 4, 7, 10],
  maj7: [0, 4, 7, 11],
  m7: [0, 3, 7, 10],
  sus2: [0, 2, 7],
  sus4: [0, 5, 7],
  dim: [0, 3, 6],
  aug: [0, 4, 8],
  "5 (power)": [0, 7],
  Octave: [0, 12],
  add9: [0, 4, 7, 14],
  m9: [0, 3, 7, 10, 14],
};

/** Every chord the stamp offers: fixed shapes, then the ones built from the scale. */
export const CHORD_NAMES: readonly string[] = [...Object.keys(CHORDS), ...Object.keys(SCALE_CHORDS)];

/**
 * The chord's pitches on `root`, dropping any above 127. Scale chords stack the scale's thirds
 * from `root`'s degree (key root and scale from `key`; chromatic without one).
 */
export function chordPitches(root: number, chord: string, key: { root: number; scale: string } = { root: 0, scale: "Chromatic" }): number[] {
  const size = SCALE_CHORDS[chord];
  if (size) return scaleChord(root, size, key.root, key.scale);
  return (CHORDS[chord] ?? [0]).map((i) => root + i).filter((p) => p >= MIN_PITCH && p <= MAX_PITCH);
}

/** Each note runs up to the next later start (chords share it); the last ones keep their length. */
export function legato(notes: readonly Note[]): Note[] {
  const starts = [...new Set(notes.map((n) => n.start))].sort((a, b) => a - b);
  return notes.map((n) => {
    const next = starts.find((s) => s >= n.start + TOGETHER);
    return next === undefined ? n : { ...n, length: tidy(next - n.start) };
  });
}

/** Mirrors the notes in time within their own span. */
export function reverse(notes: readonly Note[]): Note[] {
  if (!notes.length) return [];
  const s0 = Math.min(...notes.map((n) => n.start));
  const e0 = Math.max(...notes.map((n) => n.start + n.length));
  return notes.map((n) => ({ ...n, start: tidy(s0 + e0 - (n.start + n.length)) }));
}

/** Moves each pitch to the nearest one in the scale (down on a tie). */
export function foldToScale(notes: readonly Note[], root: number, scale: string): Note[] {
  return notes.map((n) => {
    for (let d = 0; d < 12; d++) {
      if (inScale(n.pitch - d, root, scale) && n.pitch - d >= MIN_PITCH) return { ...n, pitch: n.pitch - d };
      if (inScale(n.pitch + d, root, scale) && n.pitch + d <= MAX_PITCH) return { ...n, pitch: n.pitch + d };
    }
    return n;
  });
}

/** Random timing (± `time` beats, never before 0) and velocity (± `vel`) offsets. */
export function humanise(notes: readonly Note[], time: number, vel: number, rand: () => number = Math.random): Note[] {
  return notes.map((n) => ({
    ...n,
    start: tidy(Math.max(0, n.start + (rand() * 2 - 1) * time)),
    velocity: Math.round(Math.min(1, Math.max(0.01, n.velocity + (rand() * 2 - 1) * vel)) * 100) / 100,
  }));
}

/** Velocities scaled by `factor` (1.1 = 10 % louder), kept in 0.01..1. */
export const scaleVelocity = (notes: readonly Note[], factor: number): Note[] =>
  notes.map((n) => ({ ...n, velocity: Math.round(Math.min(1, Math.max(0.01, n.velocity * factor)) * 100) / 100 }));

/** Shifts pitches by `semis`, clamped per note. */
export const shiftPitch = (notes: readonly Note[], semis: number): Note[] => notes.map((n) => ({ ...n, pitch: clampPitch(n.pitch + semis) }));

/**
 * Notes of the track's other MIDI clips that overlap this one, in this clip's time (beats from
 * its start): shown dimmed behind the edited notes for context.
 */
export function ghostNotes(project: Project, clip: Clip): Note[] {
  const out: Note[] = [];
  for (const c of project.clips) {
    if (c.id === clip.id || c.track !== clip.track || c.content.type !== "midi") continue;
    if (c.start >= clip.start + clip.length || c.start + c.length <= clip.start) continue;
    const offset = c.start - clip.start;
    for (const n of c.content.notes) {
      if (n.start >= c.length) continue;
      const start = n.start + offset;
      if (start + n.length <= 0 || start >= clip.length) continue;
      out.push({ ...n, start });
    }
  }
  return out;
}

export const FUNCTIONS = [
  "Legato",
  "Reverse",
  "Fold to scale",
  "Humanise",
  "Velocity +10%",
  "Velocity −10%",
  "Octave up",
  "Octave down",
  "Arpeggiate up",
  "Arpeggiate down",
  "Strum",
  "Invert up",
  "Invert down",
  "Glue",
  "Chop",
] as const;
export type NoteFunction = (typeof FUNCTIONS)[number];
/** Functions that change how many notes there are: they remove and add as well as update. */
export type NoteReshape = "Glue" | "Chop";
export const isReshape = (fn: NoteFunction): fn is NoteReshape => fn === "Glue" || fn === "Chop";

/** A reshape's result: notes to update (same ids), ids to remove, notes to add. */
export interface NoteEdit {
  update: Note[];
  remove: Id[];
  add: NoteSpec[];
}

/**
 * Same-pitch notes that touch or overlap become one note from the first start to the last end,
 * keeping the first note's velocity.
 */
export function glue(notes: readonly Note[]): NoteEdit {
  const out: NoteEdit = { update: [], remove: [], add: [] };
  const sorted = [...notes].sort((a, b) => a.pitch - b.pitch || a.start - b.start || a.id - b.id);
  let head: Note | null = null;
  let end = 0;
  const flush = () => {
    if (head && Math.abs(end - (head.start + head.length)) > 1e-9) out.update.push({ ...head, length: tidy(end - head.start) });
  };
  for (const n of sorted) {
    if (head && n.pitch === head.pitch && n.start <= end + 1e-9) {
      end = Math.max(end, n.start + n.length);
      out.remove.push(n.id);
      continue;
    }
    flush();
    head = n;
    end = n.start + n.length;
  }
  flush();
  return out;
}

/** Each note cut into pieces `grid` long from its start (the last piece keeps the remainder). */
export function chop(notes: readonly Note[], grid: number): NoteEdit {
  const out: NoteEdit = { update: [], remove: [], add: [] };
  if (!(grid > 0)) return out;
  for (const n of notes) {
    const end = n.start + n.length;
    if (n.length <= grid + 1e-6) continue;
    out.update.push({ ...n, length: grid });
    for (let s = n.start + grid; s < end - 1e-6; s += grid) {
      out.add.push({ pitch: n.pitch, start: tidy(s), length: tidy(Math.min(grid, end - s)), velocity: n.velocity });
    }
  }
  return out;
}

/** Applies Glue or Chop; Chop cuts at the grid (a sixteenth with snap off). */
export const reshape = (fn: NoteReshape, notes: readonly Note[], grid: number): NoteEdit =>
  fn === "Glue" ? glue(notes) : chop(notes, grid || 0.25);

/** Applies a function-menu entry; `grid` sets the humanise amount. */
export function applyFunction(fn: Exclude<NoteFunction, NoteReshape>, notes: readonly Note[], o: { root: number; scale: string; grid: number }): Note[] {
  switch (fn) {
    case "Legato":
      return legato(notes);
    case "Reverse":
      return reverse(notes);
    case "Fold to scale":
      return foldToScale(notes, o.root, o.scale);
    case "Humanise":
      return humanise(notes, Math.min(0.05, (o.grid || 0.25) / 6), 0.08);
    case "Velocity +10%":
      return scaleVelocity(notes, 1.1);
    case "Velocity −10%":
      return scaleVelocity(notes, 1 / 1.1);
    case "Octave up":
      return shiftPitch(notes, 12);
    case "Octave down":
      return shiftPitch(notes, -12);
    case "Arpeggiate up":
      return arpeggiate(notes, o.grid || 0.25);
    case "Arpeggiate down":
      return arpeggiate(notes, o.grid || 0.25, true);
    case "Strum":
      return strum(notes, 1 / 32);
    case "Invert up":
      return invert(notes, true);
    case "Invert down":
      return invert(notes, false);
  }
}

// ---- Selection helpers ---------------------------------------------------------------------

/** Ids of every note at `pitch`, added to `base` (a keyboard double-click; Shift keeps the rest). */
export function selectPitch(notes: readonly Note[], pitch: number, base: ReadonlySet<Id> = new Set()): Set<Id> {
  const out = new Set(base);
  for (const n of notes) if (n.pitch === pitch) out.add(n.id);
  return out;
}

/** The notes not in `selected`. */
export function invertSelection(notes: readonly Note[], selected: ReadonlySet<Id>): Set<Id> {
  return new Set(notes.filter((n) => !selected.has(n.id)).map((n) => n.id));
}

/**
 * Velocities along a straight line from (`b0`, `v0`) to (`b1`, `v1`) (beats, velocity 0..1)
 * for the notes starting between the two beats; only `only` when given and non-empty. Returns
 * the notes whose velocity changes. A vertical line sets every crossed note to `v1`.
 */
export function velocityRamp(
  notes: readonly Note[],
  b0: number,
  v0: number,
  b1: number,
  v1: number,
  only?: ReadonlySet<Id>,
): Note[] {
  const [lo, hi] = [Math.min(b0, b1), Math.max(b0, b1)];
  const out: Note[] = [];
  for (const n of notes) {
    if (n.start < lo - 1e-9 || n.start > hi + 1e-9) continue;
    if (only && only.size && !only.has(n.id)) continue;
    const t = hi - lo > 1e-9 ? (n.start - b0) / (b1 - b0) : 1;
    const vel = Math.round(Math.min(1, Math.max(0.01, v0 + (v1 - v0) * t)) * 100) / 100;
    if (Math.abs(vel - n.velocity) > 1e-9) out.push({ ...n, velocity: vel });
  }
  return out;
}
