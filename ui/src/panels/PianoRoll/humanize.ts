// Pure maths for the Humanise dialog: seeded random offsets to timing, velocity and length.
// Each note draws from its own generator (the seed and the note's id), so the same settings
// always give the same result, whichever notes are selected alongside it.

import type { Note } from "../../api/types";
import { MIN_LENGTH } from "./geometry";

/** Ticks per beat (quarter note) for the timing amount. */
export const TICKS_PER_BEAT = 960;

export type TimingUnit = "ticks" | "ms";

export interface HumanizeSettings {
  /** Starts move up to ± this much (in `unit`). */
  timing: number;
  unit: TimingUnit;
  /** Velocities move up to ± this many percentage points (of full scale). */
  velocity: number;
  /** Lengths change by up to ± this percent of the note's own length. */
  length: number;
  /** Same seed, same settings, same notes: same result. */
  seed: number;
}

export const DEFAULT_HUMANIZE: HumanizeSettings = { timing: 20, unit: "ticks", velocity: 8, length: 0, seed: 1 };

const tidy = (b: number): number => Math.round(b * 1e6) / 1e6;

/** A small, fast, seeded generator (mulberry32): uniform numbers in [0, 1). */
export function seededRandom(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** The timing amount in beats (`bpm` for milliseconds). */
export const timingBeats = (s: Pick<HumanizeSettings, "timing" | "unit">, bpm: number): number =>
  s.unit === "ms" ? (Math.max(0, s.timing) / 1000) * (bpm / 60) : Math.max(0, s.timing) / TICKS_PER_BEAT;

/**
 * The notes with seeded offsets: start ± timing (never before 0), velocity ± points (kept in
 * 0.01..1, whole percent), length ± percent (never below the shortest note). Every note is
 * returned, in order.
 */
export function humanizeNotes(notes: readonly Note[], s: HumanizeSettings, bpm: number): Note[] {
  const dt = timingBeats(s, bpm);
  const dv = Math.max(0, s.velocity) / 100;
  const dl = Math.max(0, s.length) / 100;
  return notes.map((n) => {
    // Per note: the seed mixed with the id (Knuth's multiplicative hash).
    const rand = seededRandom((Math.imul(s.seed | 0, 0x9e3779b1) ^ Math.imul(n.id | 0, 0x85ebca77)) >>> 0);
    const r = () => rand() * 2 - 1;
    const t = r();
    const v = r();
    const l = r();
    return {
      ...n,
      start: dt ? tidy(Math.max(0, n.start + t * dt)) : n.start,
      velocity: dv ? Math.round(Math.min(1, Math.max(0.01, n.velocity + v * dv)) * 100) / 100 : n.velocity,
      length: dl ? tidy(Math.max(MIN_LENGTH, n.length * (1 + l * dl))) : n.length,
    };
  });
}

/** A fresh seed for the dialog's dice button. */
export const newSeed = (): number => 1 + Math.floor(Math.random() * 99999);
