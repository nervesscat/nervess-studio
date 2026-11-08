// Strum: each chord's notes start a little apart, like a guitar or harp, keeping their ends.
// Down strums low to high (a guitar's downstroke), up high to low; alternate flips each chord.

import type { Note } from "../../api/types";
import { chordsOf } from "./harmony";

export type StrumDirection = "Down" | "Up" | "Alternate";
export const STRUM_DIRECTIONS: readonly StrumDirection[] = ["Down", "Up", "Alternate"];

export interface StrumOptions {
  /** Beats between one string and the next. */
  spread: number;
  direction: StrumDirection;
  /** How much softer the last string is than the first, 0..0.5. */
  taper: number;
}

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;

/** The strummed notes (same ids); single notes stay as they are. */
export function strumChords(notes: readonly Note[], o: StrumOptions): Note[] {
  const out: Note[] = [];
  chordsOf(notes).forEach((chord, ci) => {
    if (chord.length < 2) {
      out.push(...chord);
      return;
    }
    const down = o.direction === "Down" || (o.direction === "Alternate" && ci % 2 === 0);
    const order = down ? chord : [...chord].reverse();
    order.forEach((n, i) => {
      // Never past half the note, so even fast chords keep sounding.
      const dt = Math.min(i * o.spread, n.length * 0.5);
      const t = order.length > 1 ? i / (order.length - 1) : 0;
      const velocity = Math.round(Math.min(1, Math.max(0.01, n.velocity * (1 - o.taper * t))) * 100) / 100;
      out.push({ ...n, start: tidy(n.start + dt), length: tidy(n.length - dt), velocity });
    });
  });
  return out;
}
