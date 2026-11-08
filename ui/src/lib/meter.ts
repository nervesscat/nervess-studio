// Bars through the meter changes, as `studio_core::Project::bar_start` / `bar_at` count them:
// the start meter from beat 0, then each change from its beat; a change inside a bar starts a new
// bar where it is. Pure.

import type { MeterChange } from "../api/types";
import { beatsPerBar, parsePosition, roundBeats, toPosition, type TimeSig } from "./time";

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

export interface GridLine {
  beat: number;
  /** A bar line (else a beat or subdivision). */
  bar: boolean;
  /** For a bar line: its 1-based number. */
  number: number;
}

/**
 * The grid lines from `from` to `to` beats: every `step` beats inside bars when `step` is shorter
 * than a bar, else every `everyBars` bars (bar lines only), following the meter changes.
 */
export function gridLines(runs: readonly MeterRun[], from: number, to: number, step: number, everyBars = 1): GridLine[] {
  const out: GridLine[] = [];
  for (let i = 0; i < runs.length; i++) {
    const r = runs[i];
    const end = runs[i + 1]?.at ?? Infinity;
    if (end < from || r.at > to) continue;
    const first = Math.max(0, Math.floor((from - r.at) / r.len));
    for (let n = first; ; n++) {
      const b0 = r.at + n * r.len;
      if (b0 > to || b0 >= end - EPS) break;
      const number = r.firstBar + n;
      if (step < r.len - EPS) {
        out.push({ beat: b0, bar: true, number });
        for (let b = b0 + step; b < Math.min(b0 + r.len, end) - EPS; b += step) out.push({ beat: b, bar: false, number });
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
