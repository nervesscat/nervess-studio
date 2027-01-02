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

/** The pitch class the notes open on: the root of their first chord, whichever note of it is lowest, else the lowest note. */
function openingRoot(notes: readonly Note[]): number {
  const start = Math.min(...notes.map((n) => n.start));
  const first = notes.filter((n) => n.start <= start + 1e-6).map((n) => n.pitch);
  const has = (pc: number) => first.some((p) => p % 12 === pc % 12);
  const low = Math.min(...first) % 12;
  const root = Array.from({ length: 12 }, (_, i) => (low + i) % 12).find((r) => has(r) && has(r + 7) && (has(r + 3) || has(r + 4)));
  return root ?? low;
}

/** Fits within this of each other are too close to call between a key and its relative. */
const RELATIVE_MARGIN = 0.15;

/**
 * The best key for the notes: major or minor by profile (of a key and its relative, which share
 * their notes, the one the notes open on, as the taste profile has it), then, keeping that tonic's notes, a
 * named scale (mode, pentatonic, blues) that holds every pitch class the notes use, if one is
 * a tighter fit. Null for fewer than three pitch classes.
 */
export function detectKey(notes: readonly Note[]): DetectedKey | null {
  const h = pitchHistogram(notes);
  const used = h.map((v, i) => (v > 0 ? i : -1)).filter((i) => i >= 0);
  if (used.length < 3) return null;
  let best: DetectedKey = { root: 0, scale: "Major", confidence: -2 };
  const fit = (r: number, prof: readonly number[]) =>
    correlate(
      h.map((_, i) => h[(i + r) % 12]),
      prof,
    );
  for (let r = 0; r < 12; r++) {
    for (const [scale, prof] of [["Major", MAJOR], ["Minor", MINOR]] as const) {
      const c = fit(r, prof);
      if (c > best.confidence + 1e-9) best = { root: r, scale, confidence: c };
    }
  }
  const relative = (best.root + (best.scale === "Major" ? 9 : 3)) % 12;
  if (openingRoot(notes) === relative) {
    const scale = best.scale === "Major" ? "Minor" : "Major";
    const c = fit(relative, scale === "Major" ? MAJOR : MINOR);
    if (c >= best.confidence - RELATIVE_MARGIN) best = { root: relative, scale, confidence: c };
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
