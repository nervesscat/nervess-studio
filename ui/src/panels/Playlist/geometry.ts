// Playlist geometry: beats and tracks ↔ pixels, hit-testing, gesture maths. Pure, no DOM.

import type { Clip, Id, Track } from "../../api/types";
import { roundBeats, snapTo } from "../../lib/time";

export interface View {
  /** Horizontal zoom. */
  pxPerBeat: number;
  /** Scroll in px from beat 0 / the first track. */
  scrollX: number;
  scrollY: number;
  /** Lane height. */
  trackH: number;
  /** Extra px under a row (take lanes open below it), by row; none when absent. */
  gaps?: readonly number[];
}

export const ZOOM = { min: 2, max: 400 };
export const TRACK_H = { min: 28, max: 160 };
/** Width of the grab zone at a clip's right edge. */
export const EDGE_PX = 7;

export const beatToX = (b: number, v: View) => b * v.pxPerBeat - v.scrollX;
export const xToBeat = (x: number, v: View) => (x + v.scrollX) / v.pxPerBeat;
/** The px of take lanes above row `row`. */
export function gapsAbove(row: number, v: Pick<View, "gaps">): number {
  let sum = 0;
  const g = v.gaps;
  if (g) for (let i = 0; i < Math.min(row, g.length); i++) sum += g[i] ?? 0;
  return sum;
}
export const rowTop = (row: number, v: View) => row * v.trackH + gapsAbove(row, v) - v.scrollY;
/** The row under `y` (may be outside 0..rows-1); a row's take lanes count as that row. */
export function yToRow(y: number, v: View): number {
  const at = y + v.scrollY;
  if (!v.gaps?.length || at < 0) return Math.floor(at / v.trackH);
  let top = 0;
  for (let row = 0; row < v.gaps.length; row++) {
    const bottom = top + v.trackH + (v.gaps[row] ?? 0);
    if (at < bottom) return row;
    top = bottom;
  }
  return v.gaps.length + Math.floor((at - top) / v.trackH);
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export function clipRect(clip: Pick<Clip, "start" | "length">, row: number, v: View): Rect {
  const x = beatToX(clip.start, v);
  return { x, y: rowTop(row, v) + 1, w: Math.max(2, clip.length * v.pxPerBeat), h: v.trackH - 2 };
}

/** `start` / `end`: the edges (trim, resize); `gain`: an audio clip's gain line. */
export type Zone = "body" | "start" | "end" | "gain";

/** Audio clip gain range the gain line spans, in dB (`set_audio_clip` takes more; the line stops here). */
export const GAIN_MIN_DB = -60;
export const GAIN_MAX_DB = 12;
/** Height of a clip's title strip (drawLanes uses the same). */
export const clipHead = (r: Rect) => Math.min(14, r.h / 3);

/** The y of an audio clip's gain line: 0 dB a sixth of the way down the body, -60 at the bottom. */
export function gainY(r: Rect, gainDb: number): number {
  const top = r.y + clipHead(r) + 2;
  const h = Math.max(1, r.h - clipHead(r) - 4);
  const t = (Math.max(GAIN_MIN_DB, Math.min(GAIN_MAX_DB, gainDb)) - GAIN_MIN_DB) / (GAIN_MAX_DB - GAIN_MIN_DB);
  return top + (1 - t) * h;
}

/** The gain for a y on an audio clip's body (the inverse of `gainY`), rounded to 0.1 dB. */
export function yToGain(r: Rect, y: number): number {
  const top = r.y + clipHead(r) + 2;
  const h = Math.max(1, r.h - clipHead(r) - 4);
  const t = 1 - Math.max(0, Math.min(1, (y - top) / h));
  return Math.round((GAIN_MIN_DB + t * (GAIN_MAX_DB - GAIN_MIN_DB)) * 10) / 10;
}

/** How a beat goes to the grid: `snapTo`, or `snapInMeter` where the meter changes. */
export type Snap = (beat: number, step: number, mode?: "round" | "floor" | "ceil") => number;

/** Where a start-trim drag puts a clip's start: snapped, at least a step (or a 16th) before the end. */
export function trimStart(start: number, length: number, dBeats: number, step: number, snap: Snap = snapTo): number {
  const end = start + length;
  const raw = start + dBeats;
  const s = step > 0 ? snap(raw, step) : raw;
  const min = step > 0 ? step : 0.25;
  return roundBeats(Math.max(0, Math.min(s, end - min)));
}

/** The clip under a point and which part of it (the last drawn wins, as on screen). */
export function hitClip(
  clips: readonly Clip[],
  rowOf: (track: Id) => number,
  x: number,
  y: number,
  v: View,
): { clip: Clip; zone: Zone } | null {
  for (let i = clips.length - 1; i >= 0; i--) {
    const c = clips[i];
    const row = rowOf(c.track);
    if (row < 0) continue;
    const r = clipRect(c, row, v);
    if (x < r.x || x > r.x + r.w || y < r.y || y > r.y + r.h) continue;
    // The edge zone never takes more than a third of a short clip.
    const edge = Math.min(EDGE_PX, r.w / 3);
    if (x >= r.x + r.w - edge) return { clip: c, zone: "end" };
    if (x <= r.x + edge) return { clip: c, zone: "start" };
    if (c.content.type === "audio" && r.h >= 30 && Math.abs(y - gainY(r, c.content.gain_db)) <= 3) return { clip: c, zone: "gain" };
    return { clip: c, zone: "body" };
  }
  return null;
}

/** Clips whose rectangle meets the marquee (any corner order). */
export function clipsInRect(clips: readonly Clip[], rowOf: (track: Id) => number, m: Rect, v: View): Id[] {
  const x0 = Math.min(m.x, m.x + m.w);
  const x1 = Math.max(m.x, m.x + m.w);
  const y0 = Math.min(m.y, m.y + m.h);
  const y1 = Math.max(m.y, m.y + m.h);
  return clips
    .filter((c) => {
      const row = rowOf(c.track);
      if (row < 0) return false;
      const r = clipRect(c, row, v);
      return r.x < x1 && r.x + r.w > x0 && r.y < y1 && r.y + r.h > y0;
    })
    .map((c) => c.id);
}

/**
 * The grid lines worth drawing at this zoom: the smallest of (1/4 beat, beat, bar, 2 bars, 4
 * bars...) at least `minPx` apart. Returns the step in beats.
 */
export function gridStep(pxPerBeat: number, beatsPerBar: number, minPx = 10): number {
  const steps = [0.25, 0.5, 1, beatsPerBar, beatsPerBar * 2, beatsPerBar * 4, beatsPerBar * 8, beatsPerBar * 16];
  return steps.find((s) => s * pxPerBeat >= minPx) ?? steps[steps.length - 1];
}

/** Bars between ruler numbers so labels do not collide. */
export function labelEvery(pxPerBeat: number, beatsPerBar: number, minPx = 36): number {
  let n = 1;
  while (n * beatsPerBar * pxPerBeat < minPx && n < 1024) n *= 2;
  return n;
}

/** Zooms around the pixel `anchorX` so the beat under it stays put. */
export function zoomAt(v: View, factor: number, anchorX: number): View {
  const ppb = Math.min(ZOOM.max, Math.max(ZOOM.min, v.pxPerBeat * factor));
  const beat = xToBeat(anchorX, v);
  return { ...v, pxPerBeat: ppb, scrollX: Math.max(0, beat * ppb - anchorX) };
}

export interface MoveResult {
  /** Beats every selected clip moves by. */
  dBeats: number;
  /** Rows every selected clip moves by. */
  dRows: number;
}

/** Whether a clip can be on a track: notes on an instrument's, audio on an audio track. */
export const canHold = (track: Pick<Track, "kind"> | undefined, clip: Pick<Clip, "content">): boolean => track?.kind === (clip.content.type === "midi" ? "instrument" : "audio");

/**
 * The rows `clips` can move by, as near to `want` as their kind allows: notes stay on instrument
 * tracks and audio on audio tracks, so a move over any other goes no further than the last that fits.
 */
export function rowsThatFit(want: number, clips: readonly Pick<Clip, "content" | "track">[], rowOf: (track: Id) => number, tracks: readonly Pick<Track, "kind">[]): number {
  const towards = Math.sign(want);
  for (let d = want; d !== 0; d -= towards) if (clips.every((c) => canHold(tracks[rowOf(c.track) + d], c))) return d;
  return 0;
}

/**
 * A move drag: the grabbed clip's start follows the pointer on the snap grid (relative snap
 * keeps an off-grid clip's offset when snap is off), no clip goes before beat 0 and no clip
 * leaves the track list.
 */
export function moveDelta(
  grabbed: { start: number; row: number },
  selection: readonly { start: number; row: number }[],
  dxBeats: number,
  dyRows: number,
  step: number,
  rows: number,
  snap: Snap = snapTo,
): MoveResult {
  let target = grabbed.start + dxBeats;
  if (step > 0) target = snap(target, step);
  let dBeats = roundBeats(target - grabbed.start);
  const earliest = Math.min(...selection.map((s) => s.start));
  if (earliest + dBeats < 0) dBeats = -earliest;
  const top = Math.min(...selection.map((s) => s.row));
  const bottom = Math.max(...selection.map((s) => s.row));
  const dRows = Math.max(-top, Math.min(rows - 1 - bottom, dyRows));
  return { dBeats, dRows };
}

/** A resize drag of the right edge: the end snaps to the grid, at least one step (or 1/16) long. */
export function resizeLength(start: number, length: number, dxBeats: number, step: number, snap: Snap = snapTo): number {
  let end = start + length + dxBeats;
  if (step > 0) end = snap(end, step);
  const min = step > 0 ? step : 0.0625;
  return roundBeats(Math.max(min, end - start));
}

/** Where the arrangement ends (last clip end, or the loop end), for scroll limits. */
export function songEnd(clips: readonly Clip[], loop: [number, number] | null): number {
  let end = loop ? loop[1] : 0;
  for (const c of clips) end = Math.max(end, c.start + c.length);
  return end;
}

/** A loop region from two beats in any order, snapped; null when it would be empty. */
export function loopFrom(a: number, b: number, step: number, snap: Snap = snapTo): [number, number] | null {
  let lo = Math.min(a, b);
  let hi = Math.max(a, b);
  if (step > 0) {
    lo = snap(lo, step, "floor");
    hi = snap(hi, step, "ceil");
  }
  lo = Math.max(0, roundBeats(lo));
  hi = roundBeats(hi);
  return hi > lo ? [lo, hi] : null;
}

/** Pitch range of a clip's notes for the preview, padded so one note is not a full-height bar. */
export function noteRange(pitches: readonly number[]): [number, number] {
  if (pitches.length === 0) return [60, 72];
  let lo = Math.min(...pitches);
  let hi = Math.max(...pitches);
  if (hi - lo < 12) {
    const pad = (12 - (hi - lo)) / 2;
    lo -= pad;
    hi += pad;
  }
  return [lo, hi];
}
