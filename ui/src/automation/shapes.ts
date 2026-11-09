// Shapes drawn over a range of an automation lane: LFO waves and ramps, as points in the
// target's own units. Pure, so the lane editor and tests share it.

import type { AutomationPoint, Beats } from "../api/types";

export type Shape = "sine" | "triangle" | "saw_up" | "saw_down" | "square" | "random" | "ramp_up" | "ramp_down";

export const SHAPES: { id: Shape; label: string }[] = [
  { id: "sine", label: "Sine" },
  { id: "triangle", label: "Triangle" },
  { id: "saw_up", label: "Saw up" },
  { id: "saw_down", label: "Saw down" },
  { id: "square", label: "Square" },
  { id: "random", label: "Random (S&H)" },
  { id: "ramp_up", label: "Ramp up" },
  { id: "ramp_down", label: "Ramp down" },
];

export interface ShapeSpec {
  shape: Shape;
  from: Beats;
  to: Beats;
  /** Beats per cycle (ramps ignore it). */
  period: Beats;
  /** Low and high ends on the lane's 0..1 scale. */
  lo: number;
  hi: number;
  seed?: number;
}

const r6 = (b: number) => Math.round(b * 1e6) / 1e6;

/**
 * Points (on the 0..1 scale; map them with the target's `fromNorm`) drawing the shape over
 * `from..to`. Steps are pairs of points at one beat; the sine uses 8 points a cycle with a
 * curve on each segment so it plays round.
 */
export function shapePoints(s: ShapeSpec): AutomationPoint[] {
  const { from, to, lo, hi } = s;
  if (!(to > from)) return [];
  const span = to - from;
  const period = Math.max(1 / 16, Math.min(span, s.period || span));
  const at = (beat: Beats, value: number, curve = 0): AutomationPoint => (curve ? { beat: r6(beat), value, curve } : { beat: r6(beat), value });
  const v = (u: number) => lo + (hi - lo) * u;
  const out: AutomationPoint[] = [];
  const cycles = Math.ceil(span / period - 1e-9);
  switch (s.shape) {
    case "ramp_up":
    case "ramp_down": {
      const up = s.shape === "ramp_up";
      return [at(from, v(up ? 0 : 1)), at(to, v(up ? 1 : 0))];
    }
    case "sine": {
      // Quarter-cycle segments, each bent like the sine between its ends.
      const n = 8;
      for (let c = 0; c < cycles; c++) {
        for (let i = 0; i < n; i++) {
          const b = from + (c + i / n) * period;
          if (b >= to - 1e-9) break;
          const ph = (i / n) * 2 * Math.PI;
          // Leaving an extreme the slope grows (starts slow: curve > 0); nearing one it shrinks.
          const curve = i % 4 < 2 ? 0.2 : -0.2;
          out.push(at(b, v(0.5 + 0.5 * Math.sin(ph - Math.PI / 2)), curve));
        }
      }
      const ph = (span / period) * 2 * Math.PI;
      out.push(at(to, v(0.5 + 0.5 * Math.sin(ph - Math.PI / 2))));
      return out;
    }
    case "triangle": {
      for (let c = 0; c <= cycles * 2; c++) {
        const b = from + (c * period) / 2;
        if (b > to + 1e-9) break;
        out.push(at(b, v(c % 2 === 0 ? 0 : 1)));
      }
      const last = out[out.length - 1];
      if (last.beat < to - 1e-9) {
        const frac = ((to - from) % period) / period;
        const u = frac < 0.5 ? frac * 2 : 2 - frac * 2;
        out.push(at(to, v(u)));
      }
      return out;
    }
    case "saw_up":
    case "saw_down":
    case "square":
    case "random": {
      let seed = (s.seed ?? 1) >>> 0 || 1;
      const rnd = () => {
        seed ^= seed << 13;
        seed ^= seed >>> 17;
        seed ^= seed << 5;
        return (seed >>> 0) / 4294967296;
      };
      for (let c = 0; c < cycles; c++) {
        const a = from + c * period;
        const b = Math.min(to, a + period);
        if (s.shape === "saw_up" || s.shape === "saw_down") {
          const up = s.shape === "saw_up";
          out.push(at(a, v(up ? 0 : 1)), at(b, v(up ? (b - a) / period : 1 - (b - a) / period)));
        } else if (s.shape === "square") {
          const mid = Math.min(b, a + period / 2);
          out.push(at(a, v(1)), at(mid, v(1)));
          if (mid < b - 1e-9) out.push(at(mid, v(0)), at(b, v(0)));
        } else {
          const u = rnd();
          out.push(at(a, v(u)), at(b, v(u)));
        }
      }
      return out;
    }
  }
}
