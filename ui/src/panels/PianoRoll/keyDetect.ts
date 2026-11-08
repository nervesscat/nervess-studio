// Key detection for the scale highlight: which key and scale the notes are in, from how long
// each pitch class sounds (Krumhansl-Kessler profiles for major and minor, then the church modes
// and pentatonics checked for a closer fit among the scales the roll offers).

import type { Note } from "../../api/types";
import { SCALES } from "./geometry";

const MAJOR = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR = [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

function correlate(x: readonly number[], y: readonly number[]): number {
  const mx = x.reduce((a, b) => a + b, 0) / x.length;
  const my = y.reduce((a, b) => a + b, 0) / y.length;
  let num = 0, dx = 0, dy = 0;
  for (let i = 0; i < x.length; i++) {
    num += (x[i] - mx) * (y[i] - my);
    dx += (x[i] - mx) ** 2;
    dy += (y[i] - my) ** 2;
  }
  return dx > 0 && dy > 0 ? num / Math.sqrt(dx * dy) : 0;
}

/** How long each pitch class sounds, weighted a little toward low (bass) notes. */
export function pitchHistogram(notes: readonly Note[]): number[] {
  const h = new Array(12).fill(0);
  for (const n of notes) h[((n.pitch % 12) + 12) % 12] += n.length * (n.pitch < 52 ? 1.5 : 1);
  return h;
}

export interface DetectedKey {
  root: number;
  scale: string;
  /** -1..1: how well the notes fit (below ~0.5 the guess is weak). */
  confidence: number;
}

/**
 * The best key for the notes: major or minor by profile, then, keeping that tonic's notes, a
 * named scale (mode, pentatonic, blues) that holds every pitch class the notes use, if one is
 * a tighter fit. Null for fewer than three pitch classes.
 */
export function detectKey(notes: readonly Note[]): DetectedKey | null {
  const h = pitchHistogram(notes);
  const used = h.map((v, i) => (v > 0 ? i : -1)).filter((i) => i >= 0);
  if (used.length < 3) return null;
  let best: DetectedKey = { root: 0, scale: "Major", confidence: -2 };
  for (let r = 0; r < 12; r++) {
    const rot = h.map((_, i) => h[(i + r) % 12]);
    for (const [scale, prof] of [["Major", MAJOR], ["Minor", MINOR]] as const) {
      const c = correlate(rot, prof);
      if (c > best.confidence + 1e-9) best = { root: r, scale, confidence: c };
    }
  }
  // A smaller named scale on the same tonic that holds every note used, and that the notes
  // fill out, says more (A minor pentatonic rather than A minor for a five-note riff).
  const holds = (steps: readonly number[]) => used.every((pc) => steps.includes((pc - best.root + 12) % 12));
  if (!holds(SCALES[best.scale])) return best;
  const tighter = Object.entries(SCALES)
    .filter(([name, steps]) => name !== "Chromatic" && steps.length < SCALES[best.scale].length && holds(steps) && steps.length === used.length)
    .sort((a, b) => a[1].length - b[1].length)[0];
  return tighter ? { ...best, scale: tighter[0] } : best;
}
