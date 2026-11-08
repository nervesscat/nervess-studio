// The audio clip editor's pure parts: view mapping, fade curves, the gain lane's dB scale, the
// gain envelope (hit-testing, add / move / remove) and the commands an edit sends. No DOM.

import type { AudioClipProps, Beats, Clip, Command, FadeCurve, GainPoint, Id, NormalizeMode } from "../../api/types";

/** Height of the ruler strip over the waveform. */
export const RULER_H = 18;
/** Margin left and right of the clip when it is fitted to the view, in px. */
export const PAD = 12;
/** Pointer reach of handles, points and the gain line, in px. */
export const HIT_PX = 6;

// ---- View ------------------------------------------------------------------------------

/** Horizontal zoom and scroll, in clip-local beats (0 = the clip's start). */
export interface View {
  pxPerBeat: number;
  scrollBeat: number;
  width: number;
  height: number;
}

export const MIN_PX_PER_BEAT = 4;
export const MAX_PX_PER_BEAT = 4000;

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

export const beatToX = (b: Beats, v: View) => PAD + (b - v.scrollBeat) * v.pxPerBeat;
export const xToBeat = (x: number, v: View) => (x - PAD) / v.pxPerBeat + v.scrollBeat;

/** The view that shows the whole clip (`length` beats) across `width` px. */
export function fitView(length: Beats, width: number, height: number): View {
  const pxPerBeat = clamp((width - 2 * PAD) / Math.max(1e-3, length), MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
  return { pxPerBeat, scrollBeat: 0, width, height };
}

/** Zooms by `factor` keeping the beat under `x` in place; scroll stays near the clip. */
export function zoomAt(v: View, factor: number, x: number, length: Beats): View {
  const at = xToBeat(x, v);
  const pxPerBeat = clamp(v.pxPerBeat * factor, MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
  return clampScroll({ ...v, pxPerBeat, scrollBeat: at - (x - PAD) / pxPerBeat }, length);
}

/** Keeps some of the clip in view: scroll between a little before its start and its end. */
export function clampScroll(v: View, length: Beats): View {
  const span = (v.width - 2 * PAD) / v.pxPerBeat;
  return { ...v, scrollBeat: clamp(v.scrollBeat, Math.min(0, length - span), Math.max(0, length - span * 0.25)) };
}

// ---- Time ------------------------------------------------------------------------------

export const secondsPerBeat = (bpm: number) => 60 / Math.max(1e-6, bpm);
/** Content seconds (see `GainPoint`) at clip-local beat `b`. */
export const contentSeconds = (b: Beats, offsetSeconds: number, bpm: number) => offsetSeconds + b * secondsPerBeat(bpm);
/** Clip-local beat of content second `q`. */
export const contentBeat = (q: number, offsetSeconds: number, bpm: number) => (q - offsetSeconds) / secondsPerBeat(bpm);

// ---- Fade curves (mirror `studio_core::FadeCurve::gain`) --------------------------------------

export const FADE_CURVES: readonly { value: FadeCurve; label: string }[] = [
  { value: "linear", label: "Linear" },
  { value: "equal_power", label: "Equal power" },
  { value: "exponential", label: "Exponential" },
  { value: "logarithmic", label: "Logarithmic" },
  { value: "s_curve", label: "S-curve" },
];

export const NORMALIZE_MODES: readonly { value: NormalizeMode; label: string }[] = [
  { value: "peak", label: "Peak" },
  { value: "rms", label: "RMS" },
  { value: "lufs", label: "LUFS" },
];

/** The range of normalize's peak level / ceiling and loudness target, in dB (dBFS or LUFS). */
export const NORMALIZE_MIN_DB = -60;
export const NORMALIZE_MAX_DB = 0;

/** A fade-in's gain `x` (0..1) of the way through it; a fade-out plays `curveGain(c, 1 - x)`. */
export function curveGain(curve: FadeCurve, x: number): number {
  const t = clamp(Number.isFinite(x) ? x : 0, 0, 1);
  switch (curve) {
    case "equal_power":
      return Math.sin((t * Math.PI) / 2);
    case "exponential":
      return t * t;
    case "logarithmic":
      return 1 - (1 - t) * (1 - t);
    case "s_curve":
      return 0.5 - 0.5 * Math.cos(Math.PI * t);
    default:
      return t;
  }
}

/** What a clip's props are when the model leaves them out (all defaults). */
export const DEFAULT_PROPS: AudioClipProps = {
  fade_in_curve: "linear",
  fade_out_curve: "linear",
  reversed: false,
  reverse_anchor: 0,
  normalize: false,
  normalize_peak_db: 0,
  normalize_mode: "peak",
  normalize_loudness_db: -18,
  remove_dc: false,
  gain_envelope: [],
};

export interface Fades {
  inBeats: Beats;
  outBeats: Beats;
  inCurve: FadeCurve;
  outCurve: FadeCurve;
}

/** The fades' gain at clip-local beat `b` of a clip `length` beats long. */
export function fadeGain(f: Fades, b: Beats, length: Beats): number {
  let g = 1;
  if (f.inBeats > 0 && b < f.inBeats) g *= curveGain(f.inCurve, b / f.inBeats);
  const fromEnd = length - b;
  if (f.outBeats > 0 && fromEnd < f.outBeats) g *= curveGain(f.outCurve, fromEnd / f.outBeats);
  return g;
}

export type FadeEdge = "in" | "out";

/**
 * A fade's length while its handle is dragged to clip-local beat `b`: from the clip's start
 * (fade-in) or end (fade-out) to the pointer, never negative and never into the other fade.
 */
export function dragFade(edge: FadeEdge, b: Beats, length: Beats, otherFade: Beats): Beats {
  const raw = edge === "in" ? b : length - b;
  const room = Math.max(0, length - Math.max(0, otherFade));
  return Math.round(clamp(raw, 0, room) * 1e6) / 1e6;
}

// ---- Gain lane: dB <-> 0..1 of the waveform's height ------------------------------------------

export const LANE_MAX_DB = 24;
/** At or below this the line sits on the floor (the model's floor is -144). */
export const LANE_MIN_DB = -60;
const KNOTS: readonly [pos: number, db: number][] = [
  [0, LANE_MIN_DB],
  [0.2, -36],
  [0.4, -18],
  [0.55, -9],
  [0.7, 0],
  [0.85, 9],
  [1, LANE_MAX_DB],
];

/** dB → 0..1 up the lane (0.7 = unity). */
export function dbToLane(db: number): number {
  if (!Number.isFinite(db) || db <= LANE_MIN_DB) return 0;
  if (db >= LANE_MAX_DB) return 1;
  for (let i = 1; i < KNOTS.length; i++) {
    const [p1, d1] = KNOTS[i];
    if (db <= d1) {
      const [p0, d0] = KNOTS[i - 1];
      return p0 + ((db - d0) / (d1 - d0)) * (p1 - p0);
    }
  }
  return 1;
}

/** 0..1 up the lane → dB (the bottom reads as the model's floor, -144). */
export function laneToDb(pos: number): number {
  if (pos <= 0) return -144;
  if (pos >= 1) return LANE_MAX_DB;
  for (let i = 1; i < KNOTS.length; i++) {
    const [p1, d1] = KNOTS[i];
    if (pos <= p1) {
      const [p0, d0] = KNOTS[i - 1];
      return d0 + ((pos - p0) / (p1 - p0)) * (d1 - d0);
    }
  }
  return LANE_MAX_DB;
}

/** The lane's top and bottom y (inside the waveform area, a few px in). */
export const laneTop = () => RULER_H + 6;
export const laneBottom = (v: View) => Math.max(laneTop() + 1, v.height - 6);
export const dbToY = (db: number, v: View) => laneBottom(v) - dbToLane(db) * (laneBottom(v) - laneTop());
export const yToDb = (y: number, v: View) => laneToDb((laneBottom(v) - y) / (laneBottom(v) - laneTop()));

/** dB rounded to a tenth (what a drag commits). */
export const tidyDb = (db: number) => Math.round(clamp(db, -144, LANE_MAX_DB) * 10) / 10;

// ---- Gain envelope -----------------------------------------------------------------------

/** The envelope's dB at content second `q`: linear between points, held outside (as Rust). */
export function envelopeDb(points: readonly GainPoint[], q: number): number {
  if (!points.length) return 0;
  if (q <= points[0].seconds) return points[0].db;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    if (q <= b.seconds) {
      const span = b.seconds - a.seconds;
      const t = span > 0 ? (q - a.seconds) / span : 1;
      return a.db + (b.db - a.db) * t;
    }
  }
  return points[points.length - 1].db;
}

/** Everything the gain line's position depends on. */
export interface LineMap {
  view: View;
  offsetSeconds: number;
  bpm: number;
  gainDb: number;
}

/** Canvas x of an envelope point. */
export const pointX = (p: GainPoint, m: LineMap) => beatToX(contentBeat(p.seconds, m.offsetSeconds, m.bpm), m.view);
/** Canvas y of an envelope point: clip gain plus the point's own dB. */
export const pointY = (p: GainPoint, m: LineMap) => dbToY(m.gainDb + p.db, m.view);
/** The gain line's y at canvas x (clip gain plus the envelope there). */
export function lineY(points: readonly GainPoint[], x: number, m: LineMap): number {
  const q = contentSeconds(xToBeat(x, m.view), m.offsetSeconds, m.bpm);
  return dbToY(m.gainDb + envelopeDb(points, q), m.view);
}

/** Index of the envelope point within `HIT_PX` of (x, y), the nearest; -1 when none. */
export function hitPoint(points: readonly GainPoint[], x: number, y: number, m: LineMap, reach = HIT_PX): number {
  let best = -1;
  let bestD = reach * reach;
  points.forEach((p, i) => {
    const dx = pointX(p, m) - x;
    const dy = pointY(p, m) - y;
    const d = dx * dx + dy * dy;
    if (d <= bestD) {
      bestD = d;
      best = i;
    }
  });
  return best;
}

/** Whether (x, y) is on the gain line (within `HIT_PX` vertically). */
export const onLine = (points: readonly GainPoint[], x: number, y: number, m: LineMap, reach = HIT_PX) =>
  Math.abs(lineY(points, x, m) - y) <= reach;

const tidySeconds = (s: number) => Math.round(s * 1e6) / 1e6;

/** `points` with `p` added, sorted by time, and where it landed. */
export function addPoint(points: readonly GainPoint[], p: GainPoint): { points: GainPoint[]; index: number } {
  const pt = { seconds: tidySeconds(p.seconds), db: tidyDb(p.db) };
  const out = [...points];
  let index = out.findIndex((o) => o.seconds > pt.seconds);
  if (index < 0) index = out.length;
  out.splice(index, 0, pt);
  return { points: out, index };
}

/**
 * Point `i` moved to `p`, kept between its neighbours (so the order holds) and inside the clip's
 * content seconds `[lo, hi]`.
 */
export function movePoint(points: readonly GainPoint[], i: number, p: GainPoint, lo: number, hi: number): GainPoint[] {
  if (i < 0 || i >= points.length) return [...points];
  const min = Math.max(lo, i > 0 ? points[i - 1].seconds : -Infinity);
  const max = Math.min(hi, i < points.length - 1 ? points[i + 1].seconds : Infinity);
  const out = [...points];
  out[i] = { seconds: tidySeconds(clamp(p.seconds, min, Math.max(min, max))), db: tidyDb(p.db) };
  return out;
}

export const removePoint = (points: readonly GainPoint[], i: number): GainPoint[] => points.filter((_, j) => j !== i);

// ---- Commands --------------------------------------------------------------------------

export const envelopeCommand = (clip: Id, points: readonly GainPoint[]): Command => ({
  type: "set_clip_gain_envelope",
  clip,
  points: [...points].sort((a, b) => a.seconds - b.seconds).map((p) => ({ seconds: p.seconds, db: p.db })),
});

export const fadeCommand = (clip: Id, edge: FadeEdge, beats: Beats): Command => ({
  type: "set_audio_clip",
  clip,
  [edge === "in" ? "fade_in_beats" : "fade_out_beats"]: beats,
});

export const gainCommand = (clip: Id, db: number): Command => ({ type: "set_audio_clip", clip, gain_db: tidyDb(db) });

export type PropsChange = Partial<
  Pick<
    AudioClipProps,
    "fade_in_curve" | "fade_out_curve" | "reversed" | "normalize" | "normalize_peak_db" | "normalize_mode" | "normalize_loudness_db" | "remove_dc"
  >
>;
/** One `set_audio_clip_props`; normalize's levels clamp to their range, to a tenth of a dB. */
export function propsCommand(clip: Id, change: PropsChange): Command {
  const cmd: Command = { type: "set_audio_clip_props", clip, ...change };
  for (const k of ["normalize_peak_db", "normalize_loudness_db"] as const) {
    const v = change[k];
    if (v !== undefined) cmd[k] = tidyNormalizeDb(v);
  }
  return cmd;
}

/** A normalize level clamped to `NORMALIZE_MIN_DB..NORMALIZE_MAX_DB`, to a tenth of a dB (NaN: 0). */
export const tidyNormalizeDb = (db: number) =>
  Number.isNaN(db) ? 0 : Math.round(clamp(db, NORMALIZE_MIN_DB, NORMALIZE_MAX_DB) * 10) / 10 || 0;

/** Splits `clip` at song beat `at`, or null when that is not inside it. */
export function splitCommand(clip: Pick<Clip, "id" | "start" | "length">, at: Beats): Command | null {
  const eps = 1e-6;
  if (!(at > clip.start + eps && at < clip.start + clip.length - eps)) return null;
  return { type: "split_clip", clip: clip.id, at };
}
