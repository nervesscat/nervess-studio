// Response curves the device views draw: biquad magnitudes (RBJ cookbook, as the EQ and filter
// compute them), a compressor's static gain curve, and the log-frequency / dB axes. Pure maths,
// no React: everything here is tested on its own.

export const SAMPLE_RATE = 48_000;
export const F_MIN = 20;
export const F_MAX = 20_000;

/** Frequency ↔ 0..1 along a log axis from 20 Hz to 20 kHz. */
export const freqToX = (hz: number, fMin = F_MIN, fMax = F_MAX): number => Math.log(hz / fMin) / Math.log(fMax / fMin);
export const xToFreq = (x: number, fMin = F_MIN, fMax = F_MAX): number => fMin * Math.pow(fMax / fMin, x);

/** `n` frequencies spread evenly along the log axis. */
export function logFreqs(n: number, fMin = F_MIN, fMax = F_MAX): number[] {
  return Array.from({ length: n }, (_, i) => xToFreq(i / (n - 1), fMin, fMax));
}

/** Biquad coefficients, normalised so a0 = 1. */
export interface Biquad {
  b0: number;
  b1: number;
  b2: number;
  a1: number;
  a2: number;
}

const prep = (hz: number, q: number, sr: number) => {
  const w = (2 * Math.PI * Math.min(hz, sr * 0.49)) / sr;
  return { cos: Math.cos(w), alpha: Math.sin(w) / (2 * Math.max(q, 1e-3)) };
};
const norm = (b0: number, b1: number, b2: number, a0: number, a1: number, a2: number): Biquad => ({
  b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0,
});

export function peaking(hz: number, q: number, db: number, sr = SAMPLE_RATE): Biquad {
  const a = Math.pow(10, db / 40);
  const { cos, alpha } = prep(hz, q, sr);
  return norm(1 + alpha * a, -2 * cos, 1 - alpha * a, 1 + alpha / a, -2 * cos, 1 - alpha / a);
}

export function lowShelf(hz: number, q: number, db: number, sr = SAMPLE_RATE): Biquad {
  const a = Math.pow(10, db / 40);
  const { cos, alpha } = prep(hz, q, sr);
  const s = 2 * Math.sqrt(a) * alpha;
  return norm(
    a * (a + 1 - (a - 1) * cos + s), 2 * a * (a - 1 - (a + 1) * cos), a * (a + 1 - (a - 1) * cos - s),
    a + 1 + (a - 1) * cos + s, -2 * (a - 1 + (a + 1) * cos), a + 1 + (a - 1) * cos - s,
  );
}

export function highShelf(hz: number, q: number, db: number, sr = SAMPLE_RATE): Biquad {
  const a = Math.pow(10, db / 40);
  const { cos, alpha } = prep(hz, q, sr);
  const s = 2 * Math.sqrt(a) * alpha;
  return norm(
    a * (a + 1 + (a - 1) * cos + s), -2 * a * (a - 1 + (a + 1) * cos), a * (a + 1 + (a - 1) * cos - s),
    a + 1 - (a - 1) * cos + s, 2 * (a - 1 - (a + 1) * cos), a + 1 - (a - 1) * cos - s,
  );
}

export function lowPass(hz: number, q: number, sr = SAMPLE_RATE): Biquad {
  const { cos, alpha } = prep(hz, q, sr);
  return norm((1 - cos) / 2, 1 - cos, (1 - cos) / 2, 1 + alpha, -2 * cos, 1 - alpha);
}

export function highPass(hz: number, q: number, sr = SAMPLE_RATE): Biquad {
  const { cos, alpha } = prep(hz, q, sr);
  return norm((1 + cos) / 2, -(1 + cos), (1 + cos) / 2, 1 + alpha, -2 * cos, 1 - alpha);
}

/** Constant 0 dB peak gain. */
export function bandPass(hz: number, q: number, sr = SAMPLE_RATE): Biquad {
  const { cos, alpha } = prep(hz, q, sr);
  return norm(alpha, 0, -alpha, 1 + alpha, -2 * cos, 1 - alpha);
}

export function notch(hz: number, q: number, sr = SAMPLE_RATE): Biquad {
  const { cos, alpha } = prep(hz, q, sr);
  return norm(1, -2 * cos, 1, 1 + alpha, -2 * cos, 1 - alpha);
}

/** |H(e^jw)| in dB at `hz`. */
export function magnitudeDb(f: Biquad, hz: number, sr = SAMPLE_RATE): number {
  const w = (2 * Math.PI * hz) / sr;
  const c1 = Math.cos(w), s1 = Math.sin(w), c2 = Math.cos(2 * w), s2 = Math.sin(2 * w);
  const nr = f.b0 + f.b1 * c1 + f.b2 * c2, ni = -(f.b1 * s1 + f.b2 * s2);
  const dr = 1 + f.a1 * c1 + f.a2 * c2, di = -(f.a1 * s1 + f.a2 * s2);
  const mag2 = (nr * nr + ni * ni) / Math.max(dr * dr + di * di, 1e-30);
  return 10 * Math.log10(Math.max(mag2, 1e-30));
}

/** Sum of cascaded sections' dB at each frequency. */
export const cascadeDb = (sections: readonly Biquad[], freqs: readonly number[], sr = SAMPLE_RATE): number[] =>
  freqs.map((hz) => sections.reduce((db, s) => db + magnitudeDb(s, hz, sr), 0));

/** Butterworth Qs for a 2nd-, 4th- or 8th-order cut. */
export const butterworthQs = (order: 2 | 4 | 8): number[] =>
  order === 2 ? [Math.SQRT1_2] : order === 4 ? [0.5412, 1.3066] : [0.5098, 0.6013, 0.9, 2.5629];

/** First-order (6 dB/oct) sections by the bilinear transform. */
export function onePoleLow(hz: number, sr = SAMPLE_RATE): Biquad {
  const k = Math.tan((Math.PI * Math.min(hz, sr * 0.49)) / sr);
  return { b0: k / (1 + k), b1: k / (1 + k), b2: 0, a1: (k - 1) / (k + 1), a2: 0 };
}
export function onePoleHigh(hz: number, sr = SAMPLE_RATE): Biquad {
  const k = Math.tan((Math.PI * Math.min(hz, sr * 0.49)) / sr);
  return { b0: 1 / (1 + k), b1: -1 / (1 + k), b2: 0, a1: (k - 1) / (k + 1), a2: 0 };
}

/** A Butterworth cut of order 1 to 4, or 8 (6 dB/oct per order) as cascaded sections. */
export function butterworthCut(kind: "high" | "low", hz: number, order: number, sr = SAMPLE_RATE): Biquad[] {
  const two = (q: number) => (kind === "high" ? highPass(hz, q, sr) : lowPass(hz, q, sr));
  const one = () => (kind === "high" ? onePoleHigh(hz, sr) : onePoleLow(hz, sr));
  switch (Math.round(order)) {
    case 1: return [one()];
    case 3: return [one(), two(1)];
    case 4: return butterworthQs(4).map(two);
    case 8: return butterworthQs(8).map(two);
    default: return [two(Math.SQRT1_2)];
  }
}

/** A slope label's order: "12 dB/oct" → 2, "18 dB" → 3, "24" → 4; null when it names none. */
export function slopeOrder(label: string): number | null {
  const m = /(\d+)/.exec(label);
  if (!m) return null;
  const db = Number(m[1]);
  return db % 6 === 0 && db >= 6 && db <= 48 ? db / 6 : null;
}

/**
 * A compressor's static output level (dB) for an input level: unity below the knee, 1/ratio
 * above it, a quadratic blend across a knee `knee` dB wide centred on the threshold.
 */
export function compressorOut(inDb: number, threshold: number, ratio: number, knee: number): number {
  const over = inDb - threshold;
  const slope = 1 / Math.max(ratio, 1) - 1;
  if (knee > 0 && Math.abs(over) <= knee / 2) return inDb + (slope * (over + knee / 2) ** 2) / (2 * knee);
  return over > 0 ? inDb + slope * over : inDb;
}

/** Gain reduction (dB, ≥ 0) at an input level. */
export const gainReduction = (inDb: number, threshold: number, ratio: number, knee: number): number =>
  inDb - compressorOut(inDb, threshold, ratio, knee);

/** Points as an SVG path. */
export const linePath = (pts: readonly (readonly [number, number])[]): string =>
  pts.map(([x, y], i) => `${i ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`).join("");

/** Gridline frequencies (decades and 2/5 steps) inside the axis. */
export const FREQ_GRID = [50, 100, 200, 500, 1000, 2000, 5000, 10_000];
export const freqLabel = (hz: number): string => (hz >= 1000 ? `${hz / 1000}k` : `${hz}`);

export type SvfMode = "low" | "high" | "band" | "notch" | "peak";

/**
 * A state-variable filter's response (analog prototype) in dB: damping `k` (Q = 1/k), cutoff
 * `f0`. Band is normalised to a 0 dB peak; peak is low minus high, as fx.filter mixes them.
 */
export function svfDb(mode: SvfMode, hz: number, f0: number, k: number): number {
  const w = hz / f0;
  // D(jw) = 1 - w² + j k w (normalised to w0 = 1).
  const dr = 1 - w * w, di = k * w;
  const d2 = dr * dr + di * di;
  let n2: number;
  switch (mode) {
    case "low": n2 = 1; break;
    case "high": n2 = w ** 4; break;
    case "band": n2 = k * k * w * w; break;
    case "notch": n2 = (1 - w * w) ** 2; break;
    case "peak": n2 = (1 + w * w) ** 2; break;
  }
  return 10 * Math.log10(Math.max(n2 / Math.max(d2, 1e-30), 1e-30));
}

/** fx.filter's choice labels to a mode. */
export function svfModeOf(label: string): SvfMode {
  const l = label.toLowerCase();
  if (l.includes("high")) return "high";
  if (l.includes("band")) return "band";
  if (l.includes("notch")) return "notch";
  if (l.includes("peak")) return "peak";
  return "low";
}
