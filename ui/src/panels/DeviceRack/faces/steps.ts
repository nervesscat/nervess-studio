// The drum machine face's model: one pad per sound (from the device's param groups and the
// notes a layout hint gives them) and a step grid over a MIDI clip's notes. Pure functions:
// the face renders them and sends what they return through `run`.

import type { Beats, Clip, Command, Id, Note, ParamInfo } from "../../../api/types";
import { barAt, barLength, barStart, type MeterRun } from "../../../lib/meter";
import { groupParams } from "../helpers";

export interface Pad {
  /** The param group the sound's controls are in ("Kick"). */
  name: string;
  params: ParamInfo[];
  /** The note a new step is written with; `null` when the hint gives none (no step row). */
  note: number | null;
  /** Every note that plays this sound (a step shows notes of any of them). */
  notes: number[];
}

export interface DrumLayout {
  pads: Pad[];
  /** Params outside the pad groups (kit model, drive, gain). */
  globals: ParamInfo[];
}

/** A step is a sixteenth note. */
export const STEP: Beats = 0.25;
/** Steps on one page of the grid: a bar of `bar` beats (16 in 4/4, 14 in 7/8), up to two bars of 4/4. */
export const pageSteps = (bar: Beats) => Math.max(1, Math.min(32, Math.round(bar / STEP)));
/** A new step's velocity, and an accented one's. */
export const VELOCITY = 0.8;
export const ACCENT = 1.0;

/**
 * Pads from param groups: every group the hint names a note for is a pad, in param order. With
 * no hint for a group it is still a pad (its knobs show) when it looks like a drum sound, that
 * is, has a level and a decay or tune; it just has no step row.
 */
export function drumLayout(params: readonly ParamInfo[], padNotes: Record<string, number[]> = {}): DrumLayout {
  const pads: Pad[] = [];
  const globals: ParamInfo[] = [];
  for (const g of groupParams(params)) {
    const notes = padNotes[g.name];
    const looksLikeDrum =
      g.params.some((p) => /level/i.test(p.name)) && g.params.some((p) => /decay|tune/i.test(p.name));
    if (g.name && (notes || looksLikeDrum)) pads.push({ name: g.name, params: g.params, note: notes?.[0] ?? null, notes: notes ?? [] });
    else globals.push(...g.params);
  }
  return { pads, globals };
}

/** The step a note starts in. */
export const stepOf = (start: Beats) => Math.floor(start / STEP + 1e-6);

/** Steps the clip spans. What starts past its end does not sound, so no step is offered there. */
export const stepCount = (clip: Clip) => Math.max(1, Math.ceil(clip.length / STEP - 1e-6));

export const clipNotes = (clip: Clip): Note[] => (clip.content.type === "midi" ? clip.content.notes : []);

/** The pad's notes starting in `step`. */
export function notesAt(clip: Clip, pad: Pad, step: number): Note[] {
  return clipNotes(clip).filter((n) => pad.notes.includes(n.pitch) && stepOf(n.start) === step);
}

/** Per step of the pad's row: the loudest note's velocity, or 0 for an empty step. */
export function padRow(clip: Clip, pad: Pad, steps: number): number[] {
  const row = new Array<number>(steps).fill(0);
  for (const n of clipNotes(clip)) {
    if (!pad.notes.includes(n.pitch)) continue;
    const s = stepOf(n.start);
    if (s >= 0 && s < steps) row[s] = Math.max(row[s], n.velocity || VELOCITY);
  }
  return row;
}

/** Click on a step: clears it when set, else writes the pad's note there. */
export function toggleStep(clip: Clip, pad: Pad, step: number, accent = false): Command | null {
  if (pad.note === null) return null;
  const here = notesAt(clip, pad, step);
  if (here.length) return { type: "remove_notes", clip: clip.id, notes: here.map((n) => n.id) };
  return {
    type: "add_notes",
    clip: clip.id,
    notes: [{ pitch: pad.note, start: step * STEP, length: STEP, velocity: accent ? ACCENT : VELOCITY }],
  };
}

/** A drag along a row: a hit on each empty step of it, or every hit on them gone. */
export function paintSteps(clip: Clip, pad: Pad, steps: readonly number[], on: boolean, accent = false): Command | null {
  if (pad.note === null) return null;
  if (!on) {
    const notes = steps.flatMap((s) => notesAt(clip, pad, s).map((n) => n.id));
    return notes.length ? { type: "remove_notes", clip: clip.id, notes } : null;
  }
  const pitch = pad.note;
  const empty = steps.filter((s) => notesAt(clip, pad, s).length === 0);
  if (!empty.length) return null;
  return { type: "add_notes", clip: clip.id, notes: empty.map((s) => ({ pitch, start: s * STEP, length: STEP, velocity: accent ? ACCENT : VELOCITY })) };
}

/** Accent on a set step: toggles its notes between full and normal velocity. */
export function accentStep(clip: Clip, pad: Pad, step: number): Command[] {
  const here = notesAt(clip, pad, step);
  if (!here.length) return [];
  const loud = here.every((n) => n.velocity >= ACCENT - 1e-3);
  return here.map((n) => ({ type: "update_note", clip: clip.id, note: n.id, velocity: loud ? VELOCITY : ACCENT }));
}

/** Clears the pad's row on one page of `size` steps. */
export function clearRow(clip: Clip, pad: Pad, page: number, size: number): Command | null {
  const ids = clipNotes(clip)
    .filter((n) => pad.notes.includes(n.pitch) && Math.floor(stepOf(n.start) / size) === page)
    .map((n) => n.id);
  return ids.length ? { type: "remove_notes", clip: clip.id, notes: ids } : null;
}

/** The clip the grid edits: the selected clip when it is a MIDI clip on the track, else its first. */
export function patternClip(clips: readonly Clip[], track: Id, selected: Id | null): Clip | null {
  const mine = clips.filter((c) => c.track === track && c.content.type === "midi");
  return mine.find((c) => c.id === selected) ?? [...mine].sort((a, b) => a.start - b.start)[0] ?? null;
}

/** A new one-bar pattern: the first bar after the track's last clip, in the meter there. */
export function newPattern(clips: readonly Clip[], track: Id, runs: readonly MeterRun[]): { start: Beats; length: Beats } {
  const end = Math.max(0, ...clips.filter((c) => c.track === track).map((c) => c.start + c.length));
  const { bar, into } = barAt(runs, end);
  const start = barStart(runs, into > 1e-6 ? bar + 1 : bar);
  return { start, length: barLength(runs, start) };
}

/** The step under the playhead while playing, or -1 when it is outside the clip. */
export function playStep(clip: Clip, position: Beats): number {
  const t = position - clip.start;
  if (t < 0 || t >= clip.length) return -1;
  return stepOf(t);
}
