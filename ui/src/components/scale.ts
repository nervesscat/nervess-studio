// Pure value maths shared by the widgets: normalisation (linear / log / stepped), unit
// formatting, the fader's dB curve and pan labels. No React here.

import type { Unit } from "../api/types";

/** The parts of a `ParamInfo` the maths needs (a `ParamInfo` fits as is). */
export interface ScaleParam {
  min: number;
  max: number;
  default: number;
  unit: Unit;
  choices?: readonly string[];
}

export const clamp = (v: number, lo: number, hi: number): number =>
  v < lo ? lo : v > hi ? hi : v;

/** Hz always (when min > 0); ms / seconds when they span at least two decades. */
export function isLogParam(p: ScaleParam): boolean {
  if (p.min <= 0 || p.max <= p.min) return false;
  if (p.unit === "hz") return true;
  return (p.unit === "ms" || p.unit === "seconds") && p.max / p.min >= 100;
}

/** Stepped params snap to integers: a choice index, or a 0/1 toggle. */
export const isStepped = (p: ScaleParam): boolean => p.unit === "choice" || p.unit === "toggle";

/** Value → 0..1 position along the control. */
export function toNorm(value: number, p: ScaleParam): number {
  if (p.max <= p.min) return 0;
  const v = clamp(value, p.min, p.max);
  if (isLogParam(p)) return Math.log(v / p.min) / Math.log(p.max / p.min);
  return (v - p.min) / (p.max - p.min);
}

/** 0..1 position → value (snapped to an integer for stepped params). */
export function fromNorm(n: number, p: ScaleParam): number {
  const t = clamp(n, 0, 1);
  if (isLogParam(p)) return clamp(p.min * Math.pow(p.max / p.min, t), p.min, p.max);
  const v = p.min + t * (p.max - p.min);
  return isStepped(p) ? clamp(Math.round(v), p.min, p.max) : v;
}

/** Trim "1.50" → "1.5", "2.00" → "2". */
const trim = (s: string): string => (s.includes(".") ? s.replace(/\.?0+$/, "") : s);
const signed = (v: number, s: string): string => (v > 0 ? `+${s}` : s);
/** Fixed decimals that shrink as the magnitude grows: 3 significant-ish digits. */
const fixed3 = (v: number): string => {
  const a = Math.abs(v);
  return v.toFixed(a < 10 ? 2 : a < 100 ? 1 : 0);
};

export function formatDb(db: number): string {
  if (!Number.isFinite(db) || db <= MIN_DB) return "-inf dB";
  const s = db.toFixed(1);
  return `${s === "-0.0" ? "0.0" : signed(db, s)} dB`;
}

/** A value as a short label in its unit: "440 Hz", "2.4 kHz", "-6.0 dB", "+7 st", "4.0:1". */
export function formatValue(value: number, unit: Unit, choices: readonly string[] = []): string {
  switch (unit) {
    case "hz":
      return value >= 1000 ? `${(value / 1000).toFixed(1)} kHz` : `${trim(fixed3(value))} Hz`;
    case "db":
      return formatDb(value);
    case "ms":
      return value >= 1000 ? `${(value / 1000).toFixed(2)} s` : `${trim(fixed3(value))} ms`;
    case "seconds":
      return value < 1 ? `${trim(fixed3(value * 1000))} ms` : `${value.toFixed(2)} s`;
    case "normal":
      return `${Math.round(value * 100)}%`;
    case "semitones": {
      const r = Math.round(value * 10) / 10;
      return `${signed(r, Number.isInteger(r) ? String(r) : r.toFixed(1))} st`;
    }
    case "cents":
      return `${signed(Math.round(value), String(Math.round(value)))} ct`;
    case "ratio":
      return `${value.toFixed(1)}:1`;
    case "bpm":
      return `${trim(value.toFixed(1))} BPM`;
    case "choice":
      return choices[Math.round(value)] ?? String(Math.round(value));
    case "toggle":
      return value >= 0.5 ? "On" : "Off";
    default:
      return trim(fixed3(value));
  }
}

/** A readout's two units in the param's own (kHz and Hz: 1000 and 1), the one it shows at `value` first. */
function readoutScales(value: number, unit: Unit): number[] {
  if (unit === "hz" || unit === "ms") return value >= 1000 ? [1000, 1] : [1, 1000];
  if (unit === "seconds") return value < 1 ? [0.001, 1] : [1, 0.001];
  return [1];
}

/** "-3,5" → "-3.5": a decimal comma (as typed in much of Europe) between digits, when there is no point. */
export const decimalPoint = (text: string): string => (text.includes(".") ? text : text.replace(/(\d),(\d)/, "$1.$2"));

/** Typed dB ("-6", "-6 dB", "+3", "-3,5", "-inf") → dB, the floor for -inf; null when unreadable. */
export function parseDb(text: string): number | null {
  const t = decimalPoint(text.trim().toLowerCase().replace(/\s*db$/, ""));
  if (t === "-inf" || t === "-∞" || t === "inf") return SILENT_DB;
  const v = parseFloat(t);
  return Number.isFinite(v) ? Math.max(SILENT_DB, v) : null;
}

/**
 * Typed text → a value in the param's unit, clamped to its range: "2.4k" / "2400 Hz" for Hz,
 * "50%" for normal, "250ms" or "1.5 s", a choice by its label or number, "on"/"off".
 * A bare number is in the unit the readout has at the value `shown` ("250" over "300 ms" is
 * 250 ms, over "1.20 s" too, as 250 s would be out of range). Null when unreadable.
 */
export function parseValue(text: string, p: ScaleParam, shown?: number): number | null {
  const t = decimalPoint(text.trim().toLowerCase());
  if (!t) return null;
  const fit = (v: number) => (Number.isFinite(v) ? clamp(isStepped(p) ? Math.round(v) : v, p.min, p.max) : null);
  if (p.unit === "choice") {
    const i = (p.choices ?? []).findIndex((c) => c.toLowerCase() === t);
    if (i >= 0) return fit(i);
    const j = (p.choices ?? []).findIndex((c) => c.toLowerCase().startsWith(t));
    if (j >= 0) return fit(j);
  }
  if (p.unit === "toggle") {
    if (["on", "yes", "true"].includes(t)) return p.max;
    if (["off", "no", "false"].includes(t)) return p.min;
  }
  if (p.unit === "db") return parseDb(t) === null ? null : fit(parseDb(t)!);
  const m = /^([+-]?\d*\.?\d+(?:e[+-]?\d+)?)\s*([a-z%:]*)/.exec(t);
  if (!m) return null;
  let v = parseFloat(m[1]);
  const suffix = m[2];
  if (p.unit === "hz" && (suffix.startsWith("k") || suffix === "khz")) v *= 1000;
  if (p.unit === "normal" && (suffix === "%" || (!suffix && Math.abs(v) >= 1))) v /= 100;
  if (p.unit === "ms" && suffix === "s") v *= 1000;
  if (p.unit === "seconds" && suffix === "ms") v /= 1000;
  if (!suffix && shown !== undefined) {
    v = readoutScales(shown, p.unit).map((s) => v * s).find((x) => x >= p.min && x <= p.max) ?? v;
  }
  return fit(v);
}

export const dbToGain = (db: number): number => (Number.isFinite(db) ? Math.pow(10, db / 20) : 0);
export const gainToDb = (gain: number): number => (gain > 0 ? 20 * Math.log10(gain) : -Infinity);

// ---- Fader curve ------------------------------------------------------------------------
// Piecewise linear in dB between knots, as console faders are printed: the top quarter
// covers 0..+6 dB, the low end compresses towards -inf at the bottom.

/** Anything at or below this reads as silence ("-inf"). */
export const MIN_DB = -90;
/** What a fader at the bottom commits: the model's floor (JSON cannot carry -Infinity). */
export const SILENT_DB = -144;
export const FADER_MAX_DB = 6;

const KNOTS: readonly [pos: number, db: number][] = [
  [0, MIN_DB],
  [0.04, -60],
  [0.15, -40],
  [0.3, -24],
  [0.45, -12],
  [0.6, -6],
  [0.75, 0],
  [1, FADER_MAX_DB],
];

/** dB → fader position 0..1 (0 = -inf, 0.75 = unity, 1 = +6 dB). */
export function dbToFader(db: number): number {
  if (!Number.isFinite(db) || db <= MIN_DB) return 0;
  if (db >= FADER_MAX_DB) return 1;
  for (let i = 1; i < KNOTS.length; i++) {
    const [p1, d1] = KNOTS[i];
    if (db <= d1) {
      const [p0, d0] = KNOTS[i - 1];
      return p0 + ((db - d0) / (d1 - d0)) * (p1 - p0);
    }
  }
  return 1;
}

/** Fader position 0..1 → dB (-Infinity at the very bottom). */
export function faderToDb(pos: number): number {
  if (pos <= 0) return -Infinity;
  if (pos >= 1) return FADER_MAX_DB;
  for (let i = 1; i < KNOTS.length; i++) {
    const [p1, d1] = KNOTS[i];
    if (pos <= p1) {
      const [p0, d0] = KNOTS[i - 1];
      return d0 + ((pos - p0) / (p1 - p0)) * (d1 - d0);
    }
  }
  return FADER_MAX_DB;
}

/** Typed pan → -1..1: "C", "L 32", "R100", or -100..100. Null when unreadable. */
export function parsePan(text: string): number | null {
  const t = decimalPoint(text.trim().toLowerCase());
  if (t === "c" || t === "center" || t === "centre") return 0;
  const m = /^([lr])?\s*([+-]?\d*\.?\d+)$/.exec(t);
  if (!m) return null;
  const v = parseFloat(m[2]) * (m[1] === "l" ? -1 : 1);
  return Number.isFinite(v) ? clamp(v / 100, -1, 1) : null;
}

/** Pan -1..1 → "C", "L 32", "R 100". */
export function formatPan(p: number): string {
  const v = Math.round(clamp(p, -1, 1) * 100);
  return v === 0 ? "C" : v < 0 ? `L ${-v}` : `R ${v}`;
}

// ---- Meter scale ------------------------------------------------------------------------

export const METER_MIN_DB = -60;
export const METER_MAX_DB = 6;

/** dB → 0..1 height on a meter (linear in dB over -60..+6). */
export const meterNorm = (db: number): number =>
  Number.isFinite(db) ? clamp((db - METER_MIN_DB) / (METER_MAX_DB - METER_MIN_DB), 0, 1) : 0;

/** A typed number as a field takes it: as written, within its range, and whole where its steps are. */
export const typedNumber = (v: number, step: number, min = -Infinity, max = Infinity): number =>
  clamp(Number.isInteger(step) ? Math.round(v) : Math.round(v * 1e4) / 1e4, min, max);

/** Snaps `v` to the nearest multiple of `step` from `min`, without float dust. */
export function snapStep(v: number, step: number, min = 0): number {
  if (!(step > 0)) return v;
  const s = min + Math.round((v - min) / step) * step;
  return Number(s.toFixed(8));
}
