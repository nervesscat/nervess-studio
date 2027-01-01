// Take lanes and swipe comping: which take plays where, and what a swipe makes of it. Pure.

import type { Clip, CompSegment, Id, Take } from "../../api/types";
import { roundBeats } from "../../lib/time";
import { loopFrom } from "./geometry";

const EPS = 1e-6;

/** The comp take of a clip (a MIDI comp keeps its segments on it), if any. */
export const compTake = (clip: Pick<Clip, "takes">): Take | undefined => (clip.takes ?? []).find((t) => (t.comp?.length ?? 0) > 0);

/** The takes shown as lanes: every take but the comp. */
export const laneTakes = (clip: Pick<Clip, "takes">): Take[] => (clip.takes ?? []).filter((t) => !t.comp?.length);

/**
 * The comp as it stands: the comp take's segments (those naming a take still there), else the
 * active take (or the first) over the whole clip.
 */
export function currentComp(clip: Pick<Clip, "takes" | "active_take" | "length">): CompSegment[] {
  const lanes = laneTakes(clip);
  const ids = new Set(lanes.map((t) => t.id));
  const comp = compTake(clip)?.comp?.filter((s) => ids.has(s.take)) ?? [];
  if (comp.length) return normalize(comp, clip.length);
  const take = lanes.find((t) => t.id === clip.active_take) ?? lanes[0];
  return take ? [{ take: take.id, start: 0, end: clip.length }] : [];
}

/**
 * What the clip plays now, for the lanes to mark: the comp while it plays, else the active take
 * whole (a take picked after comping leaves the comp waiting; see `swipeCommand`).
 */
export function playingComp(clip: Pick<Clip, "takes" | "active_take" | "length">): CompSegment[] {
  const comp = compTake(clip);
  if (!comp || comp.id === clip.active_take) return currentComp(clip);
  return laneTakes(clip)
    .filter((t) => t.id === clip.active_take)
    .map((t) => ({ take: t.id, start: 0, end: clip.length }));
}

/** Clamped to `0..length`, sorted, empties dropped and touching segments of one take merged. */
export function normalize(segments: readonly CompSegment[], length: number): CompSegment[] {
  const sorted = segments
    .map((s) => ({ take: s.take, start: roundBeats(Math.max(0, s.start)), end: roundBeats(Math.min(length, s.end)) }))
    .filter((s) => s.end - s.start > EPS)
    .sort((a, b) => a.start - b.start);
  const out: CompSegment[] = [];
  for (const s of sorted) {
    const last = out[out.length - 1];
    if (last && last.take === s.take && s.start <= last.end + EPS) last.end = Math.max(last.end, s.end);
    else out.push(s);
  }
  return out;
}

/** `segments` with `start..end` (beats from the clip's start) played by `take`. */
export function swipe(segments: readonly CompSegment[], take: Id, start: number, end: number, length: number): CompSegment[] {
  const lo = Math.max(0, Math.min(start, end));
  const hi = Math.min(length, Math.max(start, end));
  if (hi - lo <= EPS) return normalize(segments, length);
  const out: CompSegment[] = [];
  for (const s of segments) {
    if (s.end <= lo + EPS || s.start >= hi - EPS) {
      out.push({ ...s });
      continue;
    }
    if (s.start < lo) out.push({ take: s.take, start: s.start, end: lo });
    if (s.end > hi) out.push({ take: s.take, start: hi, end: s.end });
  }
  out.push({ take, start: lo, end: hi });
  return normalize(out, length);
}

export const sameComp = (a: readonly CompSegment[], b: readonly CompSegment[]) =>
  a.length === b.length && a.every((s, i) => s.take === b[i].take && Math.abs(s.start - b[i].start) < EPS && Math.abs(s.end - b[i].end) < EPS);

/**
 * The span a swipe from beat `a` to beat `b` (absolute) covers on a clip, snapped outward to
 * the grid (`step` 0: free), in beats from the clip's start; null when nothing is covered.
 */
export function swipeSpan(a: number, b: number, clip: Pick<Clip, "start" | "length">, step: number): [number, number] | null {
  const r = loopFrom(a, b, step);
  if (!r) return null;
  const lo = Math.max(0, roundBeats(r[0] - clip.start));
  const hi = Math.min(clip.length, roundBeats(r[1] - clip.start));
  return hi - lo > EPS ? [lo, hi] : null;
}

/** The `comp_takes` command a swipe sends, or null when it changes nothing. */
export function swipeCommand(
  clip: Pick<Clip, "id" | "takes" | "active_take" | "length">,
  take: Id,
  span: [number, number],
): { type: "comp_takes"; clip: Id; segments: CompSegment[] } | null {
  const before = currentComp(clip);
  const after = swipe(before, take, span[0], span[1], clip.length);
  // A swipe that leaves the comp as it is changes nothing, unless it brings back a comp that
  // is not playing (another take was picked since).
  const comp = compTake(clip);
  if (sameComp(before, after) && (!comp || comp.id === clip.active_take)) return null;
  return { type: "comp_takes", clip: clip.id, segments: after };
}
