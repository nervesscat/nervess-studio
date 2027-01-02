// The arpeggiator: each chord (notes starting together) becomes a run of single notes over the
// chord's length, in a pattern, across octaves, at a rate and gate. Pure: returns the notes to
// remove and the ones to add, which the editor runs as one undo step.

import type { Id, Note, NoteSpec } from "../../api/types";
import { MAX_PITCH } from "./geometry";
import { chordsOf, TOGETHER } from "./harmony";

export const ARP_PATTERNS = ["Up", "Down", "Up-down", "Down-up", "As played", "Random", "Chord"] as const;
export type ArpPattern = (typeof ARP_PATTERNS)[number];

export interface ArpOptions {
  pattern: ArpPattern;
  /** Beats per step. */
  rate: number;
  /** How much of a step each note sounds, 0.05..1. */
  gate: number;
  /** Octaves the run spans, 1..4. */
  octaves: number;
  /** Velocity of the first step of each beat over the others (0 = flat), 0..0.5. */
  accent?: number;
  /** For Random: the same seed gives the same run. */
  seed?: number;
}

export interface ArpEdit {
  remove: Id[];
  add: NoteSpec[];
}

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;

/** A small seeded generator (mulberry32). */
function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** The pitches one cycle of the pattern plays, for a chord's notes (low to high, or as given). */
export function arpCycle(chord: readonly Note[], pattern: ArpPattern, octaves: number): number[][] {
  const sorted = [...chord].sort((a, b) => a.pitch - b.pitch).map((n) => n.pitch);
  const played = [...chord].sort((a, b) => a.id - b.id).map((n) => n.pitch);
  const span = (base: number[]) => {
    const out: number[] = [];
    for (let o = 0; o < Math.max(1, Math.min(4, Math.round(octaves))); o++) for (const p of base) if (p + 12 * o <= MAX_PITCH) out.push(p + 12 * o);
    return out;
  };
  const up = span(sorted);
  switch (pattern) {
    case "Up":
    case "Random":
      return up.map((p) => [p]);
    case "Down":
      return [...up].reverse().map((p) => [p]);
    case "Up-down":
      return [...up, ...up.slice(1, -1).reverse()].map((p) => [p]);
    case "Down-up": {
      const down = [...up].reverse();
      return [...down, ...down.slice(1, -1).reverse()].map((p) => [p]);
    }
    case "As played":
      return span(played).map((p) => [p]);
    case "Chord":
      return [sorted];
  }
}

/** Arpeggiates every chord of two notes or more in `notes`; single notes stay as they are. */
export function arpeggiateChords(notes: readonly Note[], o: ArpOptions): ArpEdit {
  const out: ArpEdit = { remove: [], add: [] };
  const rate = Math.max(1 / 64, o.rate);
  const gate = Math.min(1, Math.max(0.05, o.gate));
  const rand = rng(o.seed ?? 1);
  for (const chord of chordsOf(notes)) {
    if (chord.length < 2) continue;
    // A chord that was all but on the grid gives a run that is on it.
    const first = Math.min(...chord.map((n) => n.start));
    const near = Math.round(first / rate) * rate;
    const start = Math.abs(near - first) < TOGETHER ? near : first;
    const length = Math.max(...chord.map((n) => n.length));
    const velocity = Math.max(...chord.map((n) => n.velocity));
    const cycle = arpCycle(chord, o.pattern, o.octaves);
    out.remove.push(...chord.map((n) => n.id));
    const steps = Math.max(1, Math.round(length / rate));
    for (let i = 0; i < steps; i++) {
      const at = tidy(start + i * rate);
      const pitches = o.pattern === "Random" ? cycle[Math.floor(rand() * cycle.length)] : cycle[i % cycle.length];
      const onBeat = Math.abs(at - Math.round(at)) < 1e-6;
      const v = Math.min(1, Math.max(0.01, velocity * (onBeat ? 1 : 1 - (o.accent ?? 0))));
      for (const pitch of pitches) {
        out.add.push({ pitch, start: at, length: tidy(rate * gate), velocity: Math.round(v * 100) / 100 });
      }
    }
  }
  return out;
}
