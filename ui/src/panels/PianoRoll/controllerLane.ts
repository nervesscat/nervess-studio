// Pure maths for the piano roll's controller lanes (pitch bend, aftertouch, CCs): which lanes
// there are, value ↔ y, the curve's value at a beat, and the shapes the lane's tools make
// (freehand, line, curve, point edits). Beats are clip time. No React, no canvas.
//
// A lane mirrors studio_core::controllers: breakpoints joined by straight lines, sorted by beat,
// two points on one beat make a step; pitch bend runs -1..1, everything else 0..1.

import type { Clip, ControlPoint, Controller } from "../../api/types";

/** The lane picker's choice: "velocity" (the note velocities) or a controller key. */
export type LaneChoice = "velocity" | string;

/** A stable string for a controller: "pitch_bend", "aftertouch", "cc:1". */
export const controllerKey = (c: Controller): string => (c.type === "cc" ? `cc:${c.number}` : c.type);

/** The controller a key names, or null for "velocity" and anything unknown. */
export function parseControllerKey(key: string): Controller | null {
  if (key === "pitch_bend") return { type: "pitch_bend" };
  if (key === "aftertouch") return { type: "aftertouch" };
  const m = /^cc:(\d{1,3})$/.exec(key);
  if (m && Number(m[1]) <= 127) return { type: "cc", number: Number(m[1]) };
  return null;
}

const CC_NAMES: Record<number, string> = {
  1: "Mod wheel",
  2: "Breath",
  4: "Foot",
  5: "Portamento time",
  7: "Volume",
  8: "Balance",
  10: "Pan",
  11: "Expression",
  64: "Sustain",
  65: "Portamento",
  66: "Sostenuto",
  67: "Soft pedal",
  71: "Resonance",
  72: "Release",
  73: "Attack",
  74: "Cutoff",
};

/** "Pitch bend", "Mod wheel (CC1)", "CC20". */
export function controllerLabel(c: Controller): string {
  if (c.type === "pitch_bend") return "Pitch bend";
  if (c.type === "aftertouch") return "Aftertouch";
  const name = CC_NAMES[c.number];
  return name ? `${name} (CC${c.number})` : `CC${c.number}`;
}

/** The lanes the picker always offers, in order (after Velocity). */
export const COMMON_CONTROLLERS: readonly Controller[] = [
  { type: "pitch_bend" },
  { type: "cc", number: 1 },
  { type: "aftertouch" },
  { type: "cc", number: 11 },
  { type: "cc", number: 74 },
  { type: "cc", number: 64 },
];

export interface LaneOption {
  value: LaneChoice;
  label: string;
  /** The clip has points for it. */
  used: boolean;
}

/**
 * The picker's entries: Velocity, the common controllers, any other controller the clip (or the
 * current choice) has, then "CC…" (value "cc?") for any number. Lanes with data are marked "●".
 */
export function laneOptions(clip: Clip | undefined, current: LaneChoice): LaneOption[] {
  const used = new Set((clip?.controllers ?? []).filter((l) => l.points.length).map((l) => controllerKey(l.controller)));
  const keys = COMMON_CONTROLLERS.map(controllerKey);
  const extra = [...used, current].filter((k) => k !== "velocity" && parseControllerKey(k) && !keys.includes(k));
  const all = [...keys, ...[...new Set(extra)].sort((a, b) => ccNumber(a) - ccNumber(b))];
  return [
    { value: "velocity", label: "Velocity", used: false },
    ...all.map((k) => {
      const c = parseControllerKey(k)!;
      return { value: k, label: `${used.has(k) ? "● " : ""}${controllerLabel(c)}`, used: used.has(k) };
    }),
    { value: "cc?", label: "CC…", used: false },
  ];
}
const ccNumber = (k: string) => Number(k.split(":")[1] ?? -1);

/** The value range of a controller. */
export const rangeOf = (c: Controller): [number, number] => (c.type === "pitch_bend" ? [-1, 1] : [0, 1]);
export const isBipolar = (c: Controller): boolean => c.type === "pitch_bend";
/** Where a controller rests (studio_core `Controller::neutral`). */
export function neutralOf(c: Controller): number {
  if (c.type === "cc" && c.number === 7) return 100 / 127;
  if (c.type === "cc" && c.number === 11) return 1;
  return 0;
}

const NO_POINTS: ControlPoint[] = [];

/** The clip's points for a controller (one shared empty list when it has no lane). */
export function lanePoints(clip: Clip, c: Controller): ControlPoint[] {
  const k = controllerKey(c);
  return clip.controllers?.find((l) => controllerKey(l.controller) === k)?.points ?? NO_POINTS;
}

/** A value for display: "+0.50" for pitch bend, "64" (MIDI 0..127) otherwise. */
export function formatValue(c: Controller, v: number): string {
  if (isBipolar(c)) return `${v >= 0 ? "+" : ""}${v.toFixed(2)}`;
  return String(Math.round(v * 127));
}

// ---- Value ↔ y -------------------------------------------------------------------------------

/** A lane's vertical extent on screen, in CSS px. */
export interface LaneBox {
  top: number;
  height: number;
}
/** Pixels kept free above and below the curve's range. */
export const LANE_PAD = 5;

export const clampValue = (c: Controller, v: number): number => {
  const [lo, hi] = rangeOf(c);
  return Math.min(hi, Math.max(lo, v));
};

export function valueToY(v: number, c: Controller, box: LaneBox): number {
  const [lo, hi] = rangeOf(c);
  const h = Math.max(1, box.height - 2 * LANE_PAD);
  return box.top + LANE_PAD + (1 - (v - lo) / (hi - lo)) * h;
}

/** The value at `y`, clamped to the range and rounded (to 1/1000, and to 0 near pitch bend's centre). */
export function yToValue(y: number, c: Controller, box: LaneBox): number {
  const [lo, hi] = rangeOf(c);
  const h = Math.max(1, box.height - 2 * LANE_PAD);
  const v = clampValue(c, lo + (1 - (y - box.top - LANE_PAD) / h) * (hi - lo));
  // The centre is easy to hit: within 2 px of it is exactly 0.
  if (isBipolar(c) && Math.abs(v) < (2 / h) * (hi - lo)) return 0;
  return roundValue(v);
}

export const roundValue = (v: number): number => Math.round(v * 1000) / 1000;
export const tidyBeat = (b: number): number => Math.round(b * 1e6) / 1e6;

// ---- The curve -------------------------------------------------------------------------------

/** Points sorted by beat; points on one beat keep their order (as the studio sorts them). */
export const sortPoints = (ps: readonly ControlPoint[]): ControlPoint[] => [...ps].sort((a, b) => a.beat - b.beat);

/** The curve's value at `beat` (studio_core `value_at`); null for no points. */
export function valueAt(ps: readonly ControlPoint[], beat: number): number | null {
  if (!ps.length) return null;
  let i = 0;
  while (i < ps.length && ps[i].beat <= beat) i++;
  if (i === 0) return ps[0].value;
  if (i >= ps.length) return ps[ps.length - 1].value;
  const a = ps[i - 1];
  const b = ps[i];
  const span = b.beat - a.beat;
  if (span <= 0) return b.value;
  return a.value + ((b.value - a.value) * (beat - a.beat)) / span;
}

/**
 * `ps` with the points in `from..to` (inclusive) replaced by `put`. The curve outside the span is
 * kept as it was: where an old line crossed an edge, a point holds its value there so the drawn
 * shape starts and ends with a step rather than bending what lies outside.
 */
export function replaceSpan(ps: readonly ControlPoint[], from: number, to: number, put: readonly ControlPoint[]): ControlPoint[] {
  const [a, b] = from <= to ? [from, to] : [to, from];
  const before = ps.filter((p) => p.beat < a);
  const after = ps.filter((p) => p.beat > b);
  const out = [...before];
  const at = (beat: number) => valueAt(ps, beat);
  // Hold the old value at an edge when the old curve goes on past it.
  if (before.length) {
    const va = at(a);
    if (va !== null && !put.some((p) => p.beat === a && p.value === va)) out.push({ beat: tidyBeat(a), value: roundValue(va) });
  }
  out.push(...sortPoints(put));
  if (after.length) {
    const vb = at(b);
    if (vb !== null && !put.some((p) => p.beat === b && p.value === vb)) out.push({ beat: tidyBeat(b), value: roundValue(vb) });
  }
  out.push(...after);
  return dedupe(out);
}

/** Drops exact repeats and the middle of three or more points on one beat (a step needs two). */
export function dedupe(ps: readonly ControlPoint[]): ControlPoint[] {
  const out: ControlPoint[] = [];
  for (const p of ps) {
    const last = out[out.length - 1];
    if (last && last.beat === p.beat && last.value === p.value) continue;
    const prev = out[out.length - 2];
    if (last && prev && prev.beat === p.beat && last.beat === p.beat) out[out.length - 1] = p;
    else out.push(p);
  }
  return out;
}

/**
 * Drops points that lie on the straight line between their neighbours (within `tol` of the
 * value), so a freehand stroke keeps only its corners. Steps (two points on a beat) stay.
 */
export function simplify(ps: readonly ControlPoint[], tol = 0.004): ControlPoint[] {
  if (ps.length <= 2) return [...ps];
  const out: ControlPoint[] = [ps[0]];
  for (let i = 1; i < ps.length - 1; i++) {
    const a = out[out.length - 1];
    const p = ps[i];
    const b = ps[i + 1];
    if (p.beat === a.beat || p.beat === b.beat) {
      out.push(p);
      continue;
    }
    const t = (p.beat - a.beat) / (b.beat - a.beat);
    const onLine = a.value + (b.value - a.value) * t;
    if (Math.abs(onLine - p.value) > tol) out.push(p);
  }
  out.push(ps[ps.length - 1]);
  return out;
}

/** The step freehand points are thinned to: the snap grid, or 1/64 beat with snap off. */
export const FINE_STEP = 1 / 64;
export const strokeStep = (grid: number): number => (grid > 0 ? grid : FINE_STEP);

/**
 * A freehand stroke's points: the stroke (raw samples in drawing order, any direction, joined by
 * straight lines) read off at every `step` it crosses, a later pass over a beat replacing an
 * earlier one, then thinned to its corners. Its two ends land on their nearest step.
 */
export function strokePoints(samples: readonly ControlPoint[], step: number): ControlPoint[] {
  const byStep = new Map<number, number>();
  for (let i = 1; i < samples.length; i++) {
    const a = samples[i - 1];
    const b = samples[i];
    const [lo, hi] = a.beat <= b.beat ? [a.beat, b.beat] : [b.beat, a.beat];
    for (let k = Math.max(0, Math.ceil(lo / step - 1e-9)); k * step <= hi + 1e-9; k++) {
      const t = hi > lo ? (k * step - a.beat) / (b.beat - a.beat) : 1;
      byStep.set(k, a.value + (b.value - a.value) * Math.min(1, Math.max(0, t)));
    }
  }
  for (const s of [samples[0], samples[samples.length - 1]]) {
    const k = Math.max(0, Math.round(s?.beat / step));
    if (s && !byStep.has(k)) byStep.set(k, s.value);
  }
  const ps = [...byStep.entries()].sort((a, b) => a[0] - b[0]).map(([k, v]) => ({ beat: tidyBeat(k * step), value: roundValue(v) }));
  return simplify(ps);
}

/** A freehand stroke laid over the lane: replaces what was under the stroke's span. */
export function applyStroke(ps: readonly ControlPoint[], samples: readonly ControlPoint[], step: number): ControlPoint[] {
  const stroke = strokePoints(samples, step);
  if (!stroke.length) return [...ps];
  return replaceSpan(ps, stroke[0].beat, stroke[stroke.length - 1].beat, stroke);
}

export type CurveShape = "exp" | "s";

/**
 * 0..1 → 0..1 along a curve. `bend` (about -8..8) is how strongly it bends; 0 is a straight
 * line. "exp" starts slow and ends fast for bend > 0 (the opposite for < 0); "s" eases in and
 * out for bend > 0 and rushes through the ends for < 0.
 */
export function shapeAt(t: number, shape: CurveShape, bend: number): number {
  const u = Math.min(1, Math.max(0, t));
  if (Math.abs(bend) < 1e-3) return u;
  if (shape === "exp") return (Math.exp(bend * u) - 1) / (Math.exp(bend) - 1);
  if (bend > 0) {
    // A logistic curve, rescaled to pass through (0, 0) and (1, 1).
    const f = (x: number) => 1 / (1 + Math.exp(-bend * (x - 0.5)));
    return (f(u) - f(0)) / (f(1) - f(0));
  }
  // The inverse shape: steep at the ends, flat in the middle.
  const k = -bend;
  const f = (x: number) => 1 / (1 + Math.exp(-k * (x - 0.5)));
  const lo = f(0);
  const hi = f(1);
  const y = lo + u * (hi - lo);
  return 0.5 - Math.log(1 / y - 1) / k;
}

/** The points of a straight ramp from (b0, v0) to (b1, v1), sorted. */
export function linePoints(b0: number, v0: number, b1: number, v1: number): ControlPoint[] {
  const a = { beat: tidyBeat(Math.max(0, b0)), value: roundValue(v0) };
  const b = { beat: tidyBeat(Math.max(0, b1)), value: roundValue(v1) };
  if (a.beat === b.beat) return a.value === b.value ? [a] : [a, b];
  return a.beat < b.beat ? [a, b] : [b, a];
}

/** A curve from (b0, v0) to (b1, v1) as points every `step` beats (at least 8 segments, at most 256). */
export function curvePoints(b0: number, v0: number, b1: number, v1: number, shape: CurveShape, bend: number, step: number): ControlPoint[] {
  const [s, e] = b0 <= b1 ? [{ b: b0, v: v0 }, { b: b1, v: v1 }] : [{ b: b1, v: v1 }, { b: b0, v: v0 }];
  const span = e.b - s.b;
  if (span <= 0 || Math.abs(bend) < 1e-3) return linePoints(b0, v0, b1, v1);
  const n = Math.min(256, Math.max(8, Math.round(span / Math.max(step, FINE_STEP))));
  const out: ControlPoint[] = [];
  for (let i = 0; i <= n; i++) {
    const t = i / n;
    out.push({ beat: tidyBeat(Math.max(0, s.b + span * t)), value: roundValue(s.v + (e.v - s.v) * shapeAt(t, shape, bend)) });
  }
  return simplify(out, 0.002);
}

// ---- Point edits -----------------------------------------------------------------------------

/** `ps` with `p` added (after any points on its beat); returns the new list and the point's index. */
export function addPoint(ps: readonly ControlPoint[], p: ControlPoint): { points: ControlPoint[]; index: number } {
  const q = { beat: tidyBeat(Math.max(0, p.beat)), value: roundValue(p.value) };
  let i = 0;
  while (i < ps.length && ps[i].beat <= q.beat) i++;
  return { points: [...ps.slice(0, i), q, ...ps.slice(i)], index: i };
}

export function removePoints(ps: readonly ControlPoint[], indices: ReadonlySet<number>): ControlPoint[] {
  return ps.filter((_, i) => !indices.has(i));
}

/**
 * The points in `indices` moved by `dBeat` and `dValue` (each clamped so the group stays at or
 * after beat 0 and inside the range), re-sorted; also the moved points' new indices.
 */
export function movePoints(
  ps: readonly ControlPoint[],
  indices: ReadonlySet<number>,
  dBeat: number,
  dValue: number,
  c: Controller,
): { points: ControlPoint[]; selected: Set<number> } {
  const moving = ps.filter((_, i) => indices.has(i));
  if (!moving.length) return { points: [...ps], selected: new Set() };
  const [lo, hi] = rangeOf(c);
  const db = Math.max(-Math.min(...moving.map((p) => p.beat)), dBeat);
  const dv = Math.min(hi - Math.max(...moving.map((p) => p.value)), Math.max(lo - Math.min(...moving.map((p) => p.value)), dValue));
  const tagged = ps.map((p, i) =>
    indices.has(i) ? { p: { beat: tidyBeat(p.beat + db), value: roundValue(clampValue(c, p.value + dv)) }, sel: true } : { p, sel: false },
  );
  const sorted = [...tagged].sort((a, b) => a.p.beat - b.p.beat);
  return { points: sorted.map((t) => t.p), selected: new Set(sorted.flatMap((t, i) => (t.sel ? [i] : []))) };
}

/** Screen position of a point. */
export type ToScreen = (p: ControlPoint) => { x: number; y: number };

/** The index of the point within `radius` px of (x, y), nearest first; -1 for none. */
export function hitPoint(ps: readonly ControlPoint[], x: number, y: number, at: ToScreen, radius = 5): number {
  let best = -1;
  let bestD = radius * radius;
  ps.forEach((p, i) => {
    const s = at(p);
    const d = (s.x - x) ** 2 + (s.y - y) ** 2;
    if (d <= bestD) {
      best = i;
      bestD = d;
    }
  });
  return best;
}

/** Indices of the points inside a pixel rectangle (any corner order). */
export function pointsInRect(ps: readonly ControlPoint[], r: { x0: number; y0: number; x1: number; y1: number }, at: ToScreen): Set<number> {
  const [l, rt] = [Math.min(r.x0, r.x1), Math.max(r.x0, r.x1)];
  const [t, b] = [Math.min(r.y0, r.y1), Math.max(r.y0, r.y1)];
  const out = new Set<number>();
  ps.forEach((p, i) => {
    const s = at(p);
    if (s.x >= l && s.x <= rt && s.y >= t && s.y <= b) out.add(i);
  });
  return out;
}

/** Whether two point lists are the same (to skip commands that would change nothing). */
export const samePoints = (a: readonly ControlPoint[], b: readonly ControlPoint[]): boolean =>
  a.length === b.length && a.every((p, i) => Math.abs(p.beat - b[i].beat) < 1e-9 && Math.abs(p.value - b[i].value) < 1e-6);

/** The command that sets a clip's lane to `points` (none removes it): one undo step. */
export const setLaneCommand = (clip: number, controller: Controller, points: readonly ControlPoint[]) => ({
  type: "set_controller_lane" as const,
  clip,
  controller,
  points: points.map((p) => ({ beat: p.beat, value: p.value })),
});
