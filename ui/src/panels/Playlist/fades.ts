// Audio clip fades in the arrangement: the fades as played (with the engine's automatic
// crossfades where clips overlap on a track), the corner fade handles (hit-testing, drag clamp)
// and the waveform shaped as played (gain, normalize, envelope, fades). Pure, no DOM.

import type { Clip, ClipContent, FadeCurve, Id } from "../../api/types";
import { DEFAULT_PROPS, dragFade, envelopeDb, fadeGain, type FadeEdge, type Fades } from "../AudioClip/geometry";
import { clipRect, type Rect, type View } from "./geometry";
import { dbToGain, type WaveColumn } from "./waveform";

type Audio = Extract<ClipContent, { type: "audio" }>;

export const audioOf = (c: Clip): Audio | null => (c.content.type === "audio" ? c.content : null);

/** Side of a fade handle's square, in px. */
export const HANDLE_PX = 7;
/** Pointer reach around a handle, in px. */
export const HANDLE_REACH = 6;
/** Narrowest / shortest clip that shows (and can grab) fade handles. */
export const HANDLE_MIN_W = 28;
export const HANDLE_MIN_H = 22;

// ---- Crossfades ---------------------------------------------------------------------------

/** A clip as placed (drawn or real): which lane, where, how long. */
export interface Placed {
  clip: Clip;
  start: number;
  length: number;
  row: number;
  ghost?: boolean;
}

/** An automatic crossfade: `a` (earlier, fading out) and `b` (later, fading in), as indices. */
export interface Crossfade {
  row: number;
  start: number;
  end: number;
  a: number;
  b: number;
}

const EPS = 1e-6;

/**
 * Where the engine crossfades: an audio clip that starts inside another on the same lane and
 * runs past its end overlaps it from its start to the other's end. Ghosts are left out.
 */
export function crossfades(items: readonly Placed[]): Crossfade[] {
  const byRow = new Map<number, number[]>();
  items.forEach((p, i) => {
    if (p.ghost || p.clip.content.type !== "audio" || !(p.length > 0)) return;
    const list = byRow.get(p.row);
    if (list) list.push(i);
    else byRow.set(p.row, [i]);
  });
  const out: Crossfade[] = [];
  for (const [row, list] of byRow) {
    list.sort((i, j) => items[i].start - items[j].start);
    for (let k = 0; k < list.length; k++) {
      const a = items[list[k]];
      const aEnd = a.start + a.length;
      for (let m = k + 1; m < list.length; m++) {
        const b = items[list[m]];
        if (b.start >= aEnd - EPS) break;
        if (b.start > a.start + EPS && b.start + b.length > aEnd + EPS) {
          out.push({ row, start: b.start, end: aEnd, a: list[k], b: list[m] });
        }
      }
    }
  }
  return out;
}

/** The longest crossfade each item fades in over (`in`) and out over (`out`), by index. */
export function overlapsByIndex(xf: readonly Crossfade[]): Map<number, { in: number; out: number }> {
  const m = new Map<number, { in: number; out: number }>();
  const at = (i: number) => {
    let o = m.get(i);
    if (!o) m.set(i, (o = { in: 0, out: 0 }));
    return o;
  };
  for (const x of xf) {
    const len = x.end - x.start;
    at(x.a).out = Math.max(at(x.a).out, len);
    at(x.b).in = Math.max(at(x.b).in, len);
  }
  return m;
}

/** A fade stretched to cover an overlap: longer, and equal power unless a curve was chosen. */
function grown(beats: number, curve: FadeCurve, overlap: number): [number, FadeCurve] {
  if (overlap > beats + EPS) return [overlap, curve === "linear" ? "equal_power" : curve];
  return [beats, curve];
}

/** An audio clip's fades as played: its own (or a drag's), grown over any crossfade. */
export function playedFades(a: Audio, overlap?: { in: number; out: number }, drag?: { edge: FadeEdge; beats: number }): Fades {
  const props = a.props ?? DEFAULT_PROPS;
  let fin = a.fade_in_beats;
  let fout = a.fade_out_beats;
  if (drag) {
    if (drag.edge === "in") fin = drag.beats;
    else fout = drag.beats;
  }
  const [inBeats, inCurve] = grown(fin, props.fade_in_curve, overlap?.in ?? 0);
  const [outBeats, outCurve] = grown(fout, props.fade_out_curve, overlap?.out ?? 0);
  return { inBeats, outBeats, inCurve, outCurve };
}

// ---- Fade handles -------------------------------------------------------------------------

/** Whether a clip this size shows fade handles. */
export const showsHandles = (r: Rect) => r.w >= HANDLE_MIN_W && r.h >= HANDLE_MIN_H;

/** The centre x of a fade handle: the fade's end, kept inside the clip. */
export function handleX(r: Rect, edge: FadeEdge, beats: number, pxPerBeat: number): number {
  const inset = HANDLE_PX / 2;
  const x = edge === "in" ? r.x + beats * pxPerBeat : r.x + r.w - beats * pxPerBeat;
  return Math.max(r.x + inset, Math.min(r.x + r.w - inset, x));
}

/**
 * The fade handle under (x, y): the top corners of audio clips (at the fade's end when there is
 * one), the clip drawn last first. The fade-in wins when both are in reach.
 */
export function hitFadeHandle(
  clips: readonly Clip[],
  rowOf: (track: Id) => number,
  x: number,
  y: number,
  v: View,
): { clip: Clip; edge: FadeEdge } | null {
  for (let i = clips.length - 1; i >= 0; i--) {
    const c = clips[i];
    const a = audioOf(c);
    if (!a) continue;
    const row = rowOf(c.track);
    if (row < 0) continue;
    const r = clipRect(c, row, v);
    if (x < r.x - 1 || x > r.x + r.w + 1 || y < r.y - 1 || y > r.y + r.h) continue;
    if (!showsHandles(r)) return null;
    if (y > r.y + HANDLE_PX + HANDLE_REACH / 2) return null;
    const dIn = Math.abs(x - handleX(r, "in", a.fade_in_beats, v.pxPerBeat));
    const dOut = Math.abs(x - handleX(r, "out", a.fade_out_beats, v.pxPerBeat));
    if (dIn <= HANDLE_REACH && dIn <= dOut) return { clip: c, edge: "in" };
    if (dOut <= HANDLE_REACH) return { clip: c, edge: "out" };
    return null;
  }
  return null;
}

/**
 * A fade's length while its handle is dragged to song beat `beat`: from the clip's start or end
 * to the pointer, within 0..(clip length - the other fade).
 */
export function fadeDrag(clip: Clip, edge: FadeEdge, beat: number): number {
  const a = audioOf(clip);
  if (!a) return 0;
  return dragFade(edge, beat - clip.start, clip.length, edge === "in" ? a.fade_out_beats : a.fade_in_beats);
}

/** A fade's current length. */
export const fadeOf = (clip: Clip, edge: FadeEdge) => {
  const a = audioOf(clip);
  return a ? (edge === "in" ? a.fade_in_beats : a.fade_out_beats) : 0;
};

// ---- The waveform as played ---------------------------------------------------------------

export interface Shaping {
  /** Clip gain times normalize, as an amplitude factor. */
  gain: number;
  fades: Fades;
  /** The clip's length in beats and the view's px per beat (column x → clip beat). */
  length: number;
  pxPerBeat: number;
  /** Content second at the clip's left edge, and seconds per px (column x → envelope time). */
  offsetSeconds: number;
  secondsPerPx: number;
  envelope?: readonly { seconds: number; db: number }[];
}

/** Columns (unscaled, px from the clip's left) scaled by gain, envelope and fades, in -1..1. */
export function shapeColumns(cols: readonly WaveColumn[], s: Shaping, step: number): WaveColumn[] {
  const env = s.envelope?.length ? s.envelope : null;
  const fades = s.fades.inBeats > 0 || s.fades.outBeats > 0;
  const clamp = (v: number) => Math.max(-1, Math.min(1, v));
  return cols.map((c) => {
    const mid = c.x + step / 2;
    let g = s.gain;
    if (env) g *= dbToGain(envelopeDb(env, s.offsetSeconds + mid * s.secondsPerPx));
    if (fades) g *= fadeGain(s.fades, mid / s.pxPerBeat, s.length);
    return { x: c.x, lo: clamp(c.lo * g), hi: clamp(c.hi * g) };
  });
}

/**
 * The polyline of a fade's curve over `r` (the clip body), from silent (bottom) to full (top),
 * as [x, y] pairs: `n` segments from the fade's outer edge inwards.
 */
export function fadeCurvePoints(r: Rect, edge: FadeEdge, f: Fades, length: number, pxPerBeat: number, n = 24): [number, number][] {
  const beats = edge === "in" ? f.inBeats : f.outBeats;
  if (!(beats > 0)) return [];
  const pts: [number, number][] = [];
  for (let i = 0; i <= n; i++) {
    const b = edge === "in" ? (beats * i) / n : length - beats + (beats * i) / n;
    // The curve of this fade alone (the other may overlap it on a short clip).
    const solo: Fades = edge === "in" ? { ...f, outBeats: 0 } : { ...f, inBeats: 0 };
    const g = fadeGain(solo, b, length);
    pts.push([r.x + b * pxPerBeat, r.y + (1 - g) * r.h]);
  }
  return pts;
}
