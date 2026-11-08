// The wavetable synth's tables as pure functions, for drawing. Mirrors `build` in
// crates/studio-synths/src/wave.rs: each table is `shape(position, x)` (position 0..1 from the
// first wave to the last, x 0..1 through one cycle) and each wave has its DC removed and is
// normalised to peak 1, as `Wavetable::from_fn` does. The synth also band-limits each wave;
// a drawing at this size does not need that. Change both together.

import type { ParamInfo } from "../api/types";

/** Waves per table (studio-dsp `wavetable::WAVES`). */
export const WAVES = 64;

type Shape = (p: number, x: number) => number;

const TAU = Math.PI * 2;
const s = (x: number, k: number) => Math.sin(TAU * k * x);
const sum = (n: number, f: (k: number) => number) => {
  let acc = 0;
  for (let k = 1; k <= n; k++) acc += f(k);
  return acc;
};
const fract = (v: number) => v - Math.floor(v);

/** The tables by name, in the synth's order. */
export const TABLE_SHAPES: Record<string, Shape> = {
  // Harmonics added one by one: sine to bright, buzzy additive saw.
  "Upper Waves": (p, x) => {
    const n = 1 + p * 40;
    return sum(41, (k) => (Math.min(Math.max(n - k + 1, 0), 1) * s(x, k)) / Math.pow(k, 0.8));
  },
  // Pulse narrowing from square to a thin spike.
  PWM: (p, x) => (x < 0.5 - 0.47 * p ? 1 : -1),
  // A formant sweeping up through the harmonics: vowel-like.
  Vocal: (p, x) => {
    const f1 = 2 + p * 10;
    const f2 = 2.6 * f1;
    return sum(48, (k) => (Math.exp(-(((k - f1) / 1.6) ** 2)) + 0.5 * Math.exp(-(((k - f2) / 2.5) ** 2)) + 0.25 / k) * s(x, k));
  },
  // A hard-synced saw with the slave sweeping up.
  "Sync Sweep": (p, x) => 1 - 2 * fract(x * (1 + p * 7)),
  // Drawbar registrations morphing from flute to full.
  Organ: (p, x) =>
    s(x, 1) + (0.6 + 0.4 * p) * s(x, 2) + 0.8 * p * s(x, 3) + 0.5 * p * s(x, 4) + 0.6 * p * p * s(x, 6) + 0.7 * p * p * s(x, 8),
  // Phase modulation with a rising index: the 80s digital sweep.
  "FM Digital": (p, x) => Math.sin(TAU * x + p * 8 * s(x, 2)),
  // Odd-ratio PM: clangorous, bell and metal.
  Metallic: (p, x) => Math.sin(TAU * x + (0.5 + p * 6) * s(x, 5)),
  // A saw through a resonant peak that climbs the harmonics.
  Resonant: (p, x) => {
    const peak = 2 + p * 40;
    return sum(64, (k) => ((1 + 5 * Math.exp(-(((k - peak) / 1.5) ** 2))) / k) * s(x, k));
  },
};

/** The wave nearest `position` (the synth reads it unless Interpolate is on). */
export const frameIndex = (position: number): number => Math.round(Math.min(Math.max(position, 0), 1) * (WAVES - 1));

/** Wave `index` of a table, `n` points through one cycle, DC removed and peak 1. */
export function frame(shape: Shape, index: number, n = 128): number[] {
  const p = index / (WAVES - 1);
  const raw = Array.from({ length: n }, (_, i) => shape(p, i / n));
  const dc = raw.reduce((a, b) => a + b, 0) / n;
  const peak = raw.reduce((m, v) => Math.max(m, Math.abs(v - dc)), 0);
  const norm = peak > 1e-6 ? 1 / peak : 0;
  return raw.map((v) => (v - dc) * norm);
}

/** The wave at `position` as the synth plays it: the nearest wave, or a blend of two. */
export function waveAt(shape: Shape, position: number, interpolate: boolean, n = 128): number[] {
  const x = Math.min(Math.max(position, 0), 1) * (WAVES - 1);
  if (!interpolate) return frame(shape, Math.round(x), n);
  const w = Math.min(Math.floor(x), WAVES - 2);
  const f = x - w;
  const a = frame(shape, w, n);
  const b = frame(shape, w + 1, n);
  return a.map((v, i) => v + (b[i] - v) * f);
}

export interface WaveLayout {
  table: ParamInfo;
  position: ParamInfo;
  interpolate?: ParamInfo;
}

const named = (params: readonly ParamInfo[], name: string) =>
  params.find((p) => p.name.toLowerCase() === name || p.id.toLowerCase() === name);

/** A "Table" choice of tables this module knows, with a 0..1 "Position": a wavetable. */
export function waveLayout(params: readonly ParamInfo[]): WaveLayout | null {
  const table = named(params, "table");
  const position = named(params, "position");
  if (!table || table.unit !== "choice" || !position || position.unit !== "normal") return null;
  if (!table.choices.length || !table.choices.every((c) => c in TABLE_SHAPES)) return null;
  return { table, position, interpolate: params.find((p) => p.unit === "toggle" && /interpolat/i.test(p.name)) };
}
