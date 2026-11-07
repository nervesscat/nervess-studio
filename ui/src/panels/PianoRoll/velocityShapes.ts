// Velocity shapes for the piano roll's Velocity submenu: crescendo and decrescendo across the
// notes' span, compress or expand the range around its middle, and beat accents. Pure.

import type { Note } from "../../api/types";

export type VelocityShape =
  | { kind: "ramp"; from: number; to: number }
  | { kind: "compress"; amount: number }
  | { kind: "expand"; amount: number }
  | { kind: "accent"; every: number; amount: number };

const v01 = (v: number) => Math.round(Math.min(1, Math.max(0.01, v)) * 100) / 100;

/** The notes with velocities shaped; ids, times and pitches stay. */
export function shapeVelocity(notes: readonly Note[], s: VelocityShape): Note[] {
  if (!notes.length) return [];
  switch (s.kind) {
    case "ramp": {
      const t0 = Math.min(...notes.map((n) => n.start));
      const t1 = Math.max(...notes.map((n) => n.start));
      return notes.map((n) => {
        const t = t1 > t0 ? (n.start - t0) / (t1 - t0) : 1;
        return { ...n, velocity: v01(s.from + (s.to - s.from) * t) };
      });
    }
    case "compress":
    case "expand": {
      const mean = notes.reduce((a, n) => a + n.velocity, 0) / notes.length;
      const k = s.kind === "compress" ? 1 - s.amount : 1 + s.amount;
      return notes.map((n) => ({ ...n, velocity: v01(mean + (n.velocity - mean) * k) }));
    }
    case "accent":
      return notes.map((n) => {
        const on = Math.abs(n.start / s.every - Math.round(n.start / s.every)) * s.every < 1e-6;
        return { ...n, velocity: v01(n.velocity * (on ? 1 + s.amount : 1 - s.amount / 2)) };
      });
  }
}

export const VELOCITY_SHAPES: readonly { label: string; shape: VelocityShape }[] = [
  { label: "Crescendo (40% → 100%)", shape: { kind: "ramp", from: 0.4, to: 1 } },
  { label: "Decrescendo (100% → 40%)", shape: { kind: "ramp", from: 1, to: 0.4 } },
  { label: "Compress the range by half", shape: { kind: "compress", amount: 0.5 } },
  { label: "Expand the range by half", shape: { kind: "expand", amount: 0.5 } },
  { label: "Accent each beat", shape: { kind: "accent", every: 1, amount: 0.2 } },
  { label: "Accent each bar's downbeat", shape: { kind: "accent", every: 4, amount: 0.25 } },
];
