// Step input: notes played on a MIDI keyboard land at the piano roll's cursor, one step long,
// and the cursor moves on a step when every key is up. Keys held together make a chord on the
// same step. Pure state: the editor feeds it key events and commits what it returns.

import type { NoteSpec } from "../../api/types";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;

export interface StepState {
  /** Where the next step starts (clip beats). */
  cursor: number;
  /** Keys down now. */
  held: ReadonlySet<number>;
  /** The notes of the step being played (committed when every key is up). */
  chord: readonly NoteSpec[];
}

export const stepStart = (cursor: number): StepState => ({ cursor, held: new Set(), chord: [] });

/** The result of a key event: the next state, and notes to add now (a finished step). */
export interface StepResult {
  state: StepState;
  commit: NoteSpec[];
}

/**
 * A key goes down: its note joins the step at the cursor (`length` beats, `gate` of it
 * sounding: 1 = legato, 0.5 = staccato). A repeated key in one chord is ignored.
 */
export function stepKeyDown(s: StepState, pitch: number, velocity: number, length: number, gate = 1): StepResult {
  const held = new Set(s.held).add(pitch);
  if (s.chord.some((n) => n.pitch === pitch)) return { state: { ...s, held }, commit: [] };
  const note: NoteSpec = {
    pitch,
    start: s.cursor,
    length: tidy(Math.max(1 / 64, length * Math.min(1, Math.max(0.05, gate)))),
    velocity: Math.round(Math.min(1, Math.max(0.01, velocity)) * 100) / 100,
  };
  return { state: { ...s, held, chord: [...s.chord, note] }, commit: [] };
}

/** A key comes up: when it was the last one held, the step is committed and the cursor moves on. */
export function stepKeyUp(s: StepState, pitch: number, length: number): StepResult {
  const held = new Set(s.held);
  held.delete(pitch);
  if (held.size > 0 || s.chord.length === 0) return { state: { ...s, held }, commit: [] };
  return { state: { cursor: tidy(s.cursor + length), held, chord: [] }, commit: [...s.chord] };
}

/** A rest: the cursor moves a step on (committing a chord still held, if any). */
export function stepRest(s: StepState, length: number): StepResult {
  return { state: { cursor: tidy(s.cursor + length), held: new Set(), chord: [] }, commit: [...s.chord] };
}

/** Back a step (never before 0), dropping a chord not yet committed. */
export const stepBack = (s: StepState, length: number): StepState => ({ cursor: tidy(Math.max(0, s.cursor - length)), held: new Set(), chord: [] });

/** The clip length that fits notes ending at `end`: whole bars, never shorter than `length`. */
export function grownLength(length: number, end: number, bar: number): number {
  if (end <= length + 1e-9) return length;
  return tidy(Math.ceil((end - 1e-9) / bar) * bar);
}
