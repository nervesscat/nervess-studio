// Clock time through the project's tempo map, as studio-core's beats_to_seconds does. Pure.

import type { TempoChange } from "../../api/types";

/** Seconds from the start to `beats`, following the tempo changes (sorted by beat). */
export function beatsToSeconds(beats: number, bpm: number, changes: readonly TempoChange[] = []): number {
  let seconds = 0;
  let at = 0;
  let tempo = bpm;
  for (const c of changes) {
    if (c.beat >= beats) break;
    seconds += ((c.beat - at) * 60) / tempo;
    at = c.beat;
    tempo = c.bpm;
  }
  return seconds + ((beats - at) * 60) / tempo;
}

/** The beat reached `seconds` after the start: the inverse of `beatsToSeconds`. */
export function secondsToBeats(seconds: number, bpm: number, changes: readonly TempoChange[] = []): number {
  let at = 0;
  let tempo = bpm;
  let elapsed = 0;
  for (const c of changes) {
    const span = ((c.beat - at) * 60) / tempo;
    if (elapsed + span > seconds) break;
    elapsed += span;
    at = c.beat;
    tempo = c.bpm;
  }
  return at + ((seconds - elapsed) * tempo) / 60;
}

/** The tempo in force at `beats`. */
export function tempoAt(beats: number, bpm: number, changes: readonly TempoChange[] = []): number {
  let tempo = bpm;
  for (const c of changes) {
    if (c.beat > beats) break;
    tempo = c.bpm;
  }
  return tempo;
}

/** "m:ss.cs" for `beats`, through the tempo map. */
export function formatClockAt(beats: number, bpm: number, changes: readonly TempoChange[] = []): string {
  const s = Math.max(0, beatsToSeconds(beats, bpm, changes));
  const m = Math.floor(s / 60);
  const rest = s - m * 60;
  return `${m}:${rest.toFixed(2).padStart(5, "0")}`;
}

/** A clock time typed into the position display: "83.5s", "1:23.5s" or "1m23s"; else null. */
export function parseClock(text: string): number | null {
  const t = text.trim().toLowerCase();
  let m = /^(\d+(?:\.\d+)?)\s*s$/.exec(t);
  if (m) return Number(m[1]);
  m = /^(\d+):(\d{1,2}(?:\.\d+)?)\s*s$/.exec(t) ?? /^(\d+)\s*m\s*(\d{1,2}(?:\.\d+)?)\s*s?$/.exec(t);
  if (m && Number(m[2]) < 60) return Number(m[1]) * 60 + Number(m[2]);
  return null;
}
