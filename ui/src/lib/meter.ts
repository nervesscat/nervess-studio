// Bars through the meter changes, as `studio_core::Project::bar_start` / `bar_at` count them:
// the start meter from beat 0, then each change from its beat; a change inside a bar starts a new
// bar where it is. Pure.

import type { MeterChange } from "../api/types";
import { beatsPerBar, parsePosition, roundBeats, sigBeat, snapTo, toPosition, type TimeSig } from "./time";

/** A stretch of one meter: from `at` (to the next run), bars `len` beats long, the first `firstBar`. */
export interface MeterRun {
  at: number;
  len: number;
  sig: TimeSig;
  firstBar: number;
}

const EPS = 1e-9;

export function meterRuns(start: TimeSig, changes: readonly MeterChange[] = []): MeterRun[] {
  const runs: MeterRun[] = [{ at: 0, len: Math.max(1e-6, beatsPerBar(start)), sig: start, firstBar: 1 }];
  for (const c of [...changes].sort((a, b) => a.beat - b.beat)) {
    const prev = runs[runs.length - 1];
    if (c.beat <= prev.at + EPS) continue;
    const bars = Math.max(0, Math.ceil((c.beat - prev.at) / prev.len - EPS));
    const sig: TimeSig = [c.numerator, c.denominator];
    runs.push({ at: c.beat, len: Math.max(1e-6, beatsPerBar(sig)), sig, firstBar: prev.firstBar + bars });
  }
  return runs;
}

function runAt(runs: readonly MeterRun[], beat: number): MeterRun {
  let r = runs[0];
  for (const x of runs) if (x.at <= beat + EPS) r = x;
  return r;
}

/** The meter in force at `beat`. */
export const meterAt = (runs: readonly MeterRun[], beat: number): TimeSig => runAt(runs, beat).sig;

/** The 1-based bar `beat` falls in, and the beats it is into that bar. */
export function barAt(runs: readonly MeterRun[], beat: number): { bar: number; into: number } {
  const r = runAt(runs, beat);
  const into = Math.max(0, beat - r.at);
  const n = Math.floor(into / r.len + EPS);
  return { bar: r.firstBar + n, into: Math.max(0, into - n * r.len) };
}

/** The beat where 1-based `bar` starts. */
export function barStart(runs: readonly MeterRun[], bar: number): number {
  let r = runs[0];
  for (const x of runs) if (x.firstBar <= bar) r = x;
  return r.at + Math.max(0, bar - r.firstBar) * r.len;
}

/** The start of the bar `beat` is in (rounded to the nearer bar line with `round`). */
export function snapToBar(runs: readonly MeterRun[], beat: number, round = false): number {
  const { bar, into } = barAt(runs, beat);
  const start = barStart(runs, bar);
  if (!round) return start;
  const next = barStart(runs, bar + 1);
  return into > (next - start) / 2 ? next : start;
}

/** A grid `step` of the start meter (`snapStep`) in the meter at `beat`: a bar of 4/4 is a bar of 3/4 there. */
export function stepInMeter(runs: readonly MeterRun[], beat: number, step: number): number {
  const r = runAt(runs, beat);
  const first = runs[0];
  if (step >= first.len - EPS) return (step / first.len) * r.len;
  // Quarters in a meter of eighths are quarters everywhere.
  return step > sigBeat(first.sig) + EPS ? Math.min(step, r.len) : (step / sigBeat(first.sig)) * sigBeat(r.sig);
}

/**
 * `snapTo` on the grid the ruler draws. `step` is a step of the start meter (`snapStep`): a bar of 4/4
 * is a bar of 3/4 after a change to it, and the lines are counted from the change.
 */
export function snapInMeter(runs: readonly MeterRun[], beat: number, step: number, mode: "round" | "floor" | "ceil" = "round"): number {
  if (!(step > 0)) return beat;
  const r = runAt(runs, beat);
  const own = stepInMeter(runs, beat, step);
  // Inside a bar the lines are counted from its start: a bar of 7/8 holds three quarters and a half.
  const inBar = own < r.len - EPS;
  const from = inBar ? r.at + Math.floor((beat - r.at) / r.len + EPS) * r.len : r.at;
  let to = from + snapTo(beat - from, own, mode);
  const line = Math.min(inBar ? from + r.len : Infinity, runs[runs.indexOf(r) + 1]?.at ?? Infinity);
  if (to > line || (mode === "round" && line - beat < Math.abs(beat - to))) to = line;
  return roundBeats(to);
}

/** The length of the bar `beat` is in. */
export const barLength = (runs: readonly MeterRun[], beat: number): number => runAt(runs, beat).len;

type Song = { time_signature: TimeSig; meter_changes?: readonly MeterChange[] };

/** The song's meter at `beat`. */
export const sigAt = (song: Song, beat: number): TimeSig => meterAt(meterRuns(song.time_signature, song.meter_changes), beat);

/**
 * The bar line before (`dir` −1) or after (+1) `beat`. On a bar line it moves a whole bar, so
 * repeated presses walk bar by bar; it never goes below 0.
 */
export function stepBarIn(runs: readonly MeterRun[], beat: number, dir: -1 | 1): number {
  // A hair before a line counts as on it.
  const { bar, into } = barAt(runs, beat + 1e-6);
  return barStart(runs, dir > 0 ? bar + 1 : into > 2e-6 ? bar : Math.max(1, bar - 1));
}

/** The start of the bar `beat` is in, through the song's meter changes. */
export const barOf = (song: Song | null, beat: number): number =>
  song ? snapToBar(meterRuns(song.time_signature, song.meter_changes), beat) : 0;

export interface GridLine {
  beat: number;
  /** A bar line (else a beat or subdivision). */
  bar: boolean;
  /** For a bar line: its 1-based number. */
  number: number;
}

/**
 * The grid lines from `from` to `to` beats: every `step` (in the meter there, `stepInMeter`) inside bars when it is
 * shorter than a bar, else every `everyBars` bars (bar lines only), following the meter changes.
 */
export function gridLines(runs: readonly MeterRun[], from: number, to: number, step: number, everyBars = 1): GridLine[] {
  const out: GridLine[] = [];
  for (let i = 0; i < runs.length; i++) {
    const r = runs[i];
    const end = runs[i + 1]?.at ?? Infinity;
    const own = stepInMeter(runs, r.at, step);
    if (end < from || r.at > to) continue;
    const first = Math.max(0, Math.floor((from - r.at) / r.len));
    for (let n = first; ; n++) {
      const b0 = r.at + n * r.len;
      if (b0 > to || b0 >= end - EPS) break;
      const number = r.firstBar + n;
      if (own < r.len - EPS) {
        out.push({ beat: b0, bar: true, number });
        for (let b = b0 + own; b < Math.min(b0 + r.len, end) - EPS; b += own) out.push({ beat: b, bar: false, number });
      } else if ((number - 1) % Math.max(1, everyBars) === 0 || n === 0) {
        out.push({ beat: b0, bar: true, number });
      }
    }
  }
  return out.filter((l) => l.beat >= from - EPS && l.beat <= to + EPS);
}

/** "bar:beat:tick" through the meter changes (as `formatPosition` does for one meter). */
export function formatPositionIn(runs: readonly MeterRun[], beats: number): string {
  const b = Math.max(0, beats);
  const { bar, into } = barAt(runs, b);
  const p = toPosition(into, meterAt(runs, b));
  return `${bar}:${p.beat}:${String(p.tick).padStart(3, "0")}`;
}

/** Parses "bar[:beat[:tick]]" through the meter changes; null when it is not a position. */
export function parsePositionIn(runs: readonly MeterRun[], text: string): number | null {
  const parts = text.trim().split(/[:.]/).filter((s) => s !== "");
  const bar = Number(parts[0]);
  if (!parts.length || !Number.isInteger(bar) || bar < 1) return null;
  const start = barStart(runs, bar);
  const into = parsePosition(["1", ...parts.slice(1)].join(":"), meterAt(runs, start));
  return into === null ? null : roundBeats(start + into);
}
