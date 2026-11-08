// The chord track: the chords a clip's notes spell over time, named along the top of the grid
// (where the set of sounding notes changes, a new chord starts). Pure functions over notes.

import type { Note } from "../../api/types";
import { chordName } from "./harmony";

export interface ChordSpan {
  start: number;
  end: number;
  /** "Am7", "C/E"; null where the sounding notes spell no chord. */
  name: string | null;
}

/** Spans shorter than this (beats) are passing tones, not chords. */
const MIN_SPAN = 1 / 8;

/**
 * The chords the notes spell, in time order within `0..length`: each span is a stretch where
 * the same notes sound, named by them; adjacent spans of one name merge, short unnamed ones are
 * absorbed into the chord before them, and silence is left out.
 */
export function chordTrack(notes: readonly Note[], length: number): ChordSpan[] {
  const edges = new Set<number>([0, length]);
  for (const n of notes) {
    if (n.start >= length) continue;
    edges.add(Math.max(0, n.start));
    edges.add(Math.min(length, n.start + n.length));
  }
  const times = [...edges].sort((a, b) => a - b);
  const spans: ChordSpan[] = [];
  for (let i = 0; i + 1 < times.length; i++) {
    const [a, b] = [times[i], times[i + 1]];
    if (b - a < 1e-9) continue;
    const sounding = notes.filter((n) => n.start < b - 1e-9 && n.start + n.length > a + 1e-9).map((n) => n.pitch);
    if (sounding.length === 0) continue;
    spans.push({ start: a, end: b, name: chordName(sounding) });
  }
  const out: ChordSpan[] = [];
  for (const s of spans) {
    const prev = out[out.length - 1];
    const touches = prev && Math.abs(prev.end - s.start) < 1e-9;
    if (touches && (prev.name === s.name || (s.end - s.start < MIN_SPAN && s.name === null))) {
      prev.end = s.end;
    } else {
      out.push({ ...s });
    }
  }
  return out.filter((s) => s.name !== null || s.end - s.start >= MIN_SPAN);
}

/** The named spans as text, for tests and the accessible label ("C | Am | F | G"). */
export const chordTrackText = (spans: readonly ChordSpan[]): string =>
  spans
    .filter((s) => s.name)
    .map((s) => s.name)
    .join(" | ");
