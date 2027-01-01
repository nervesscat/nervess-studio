// Automation lanes in the playlist: which targets a track offers, value ↔ height, the shape of
// a lane between points (as the engine plays it), point edits, and the rows the playlist shows
// under each track. What a track offers, and the scale of each target, are the shared ones
// (automation/model.ts): a lane looks the same here, in the strip below and in the piano roll.
// Pure, no DOM.

import type { AutomationLane, AutomationPoint, AutomationTarget, Beats, DeviceInfo, Id, Project, Track } from "../../api/types";
import { laneTargets as sharedTargets, masterTargets, targetKey, type LaneTarget as SharedTarget } from "../../automation/model";
import type { TrackRow } from "./groups";

export { targetKey };

/** How a lane's values map to its height (0 bottom, 1 top), read, and where a fresh lane sits. */
export interface LaneRange extends Pick<SharedTarget, "toNorm" | "fromNorm" | "format" | "parse"> {
  /** The target's manual value. */
  value: number;
}

export interface LaneTarget {
  target: AutomationTarget;
  label: string;
  /** In a list: its heading and its name under it. */
  group: string;
  short: string;
  range: LaneRange;
}

const ofShared = ({ target, label, group, short, toNorm, fromNorm, format, parse, current }: SharedTarget): LaneTarget => ({ target, label, group, short, range: { toNorm, fromNorm, format, parse, value: current } });

/** The track a lane belongs to in the playlist (a device lane: the track holding the device). */
export function laneTrack(project: Pick<Project, "tracks">, t: AutomationTarget): Id | null {
  if (t.type === "track_volume" || t.type === "track_pan" || t.type === "send_level") return t.track;
  if (t.type === "master_volume") return null;
  const owner = project.tracks.find((tr) => tr.instrument?.id === t.device || tr.bus.effects.some((d) => d.id === t.device));
  return owner?.id ?? null;
}

/** Everything on a track that can be automated: its fader, pan and sends, then each device's params. */
export const laneTargets = (track: Track, devices: readonly DeviceInfo[], tracks: readonly Track[] = []): LaneTarget[] =>
  sharedTargets(track, devices, tracks).map(ofShared);

/** The label and range of an existing lane's target. */
export function describeTarget(project: Pick<Project, "tracks" | "master">, devices: readonly DeviceInfo[], t: AutomationTarget): LaneTarget {
  const id = laneTrack(project, t);
  const track = project.tracks.find((tr) => tr.id === id);
  const found = t.type === "master_volume" ? masterTargets(project.master, devices) : track ? sharedTargets(track, devices, project.tracks) : [];
  const hit = found.find((x) => x.key === targetKey(t));
  if (hit) return t.type === "master_volume" ? { ...ofShared(hit), label: "Master volume" } : ofShared(hit);
  const label = t.type === "device_param" ? t.param : "Lane";
  return { target: t, label, group: "", short: label, range: { toNorm: (v) => v, fromNorm: (n) => n, format: (v) => v.toFixed(2), parse: (text) => (Number.isFinite(parseFloat(text)) ? parseFloat(text) : null), value: 0 } };
}

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/** Height in a lane (top `y0`, height `h`, a small margin kept) for a value. */
export function valueToY(v: number, r: LaneRange, y0: number, h: number, pad = 4): number {
  return y0 + pad + (1 - clamp(r.toNorm(v), 0, 1)) * (h - 2 * pad);
}

export function yToValue(y: number, r: LaneRange, y0: number, h: number, pad = 4): number {
  return r.fromNorm(clamp(1 - (y - y0 - pad) / Math.max(1, h - 2 * pad), 0, 1));
}

/** The lane's value at a beat, as the engine plays it: holds outside, curved segments inside. */
export function valueAt(points: readonly AutomationPoint[], beat: Beats, fallback: number): number {
  if (!points.length) return fallback;
  if (beat <= points[0].beat) return points[0].value;
  const last = points[points.length - 1];
  if (beat >= last.beat) return last.value;
  // The last point at or before the beat (a step has two points on one beat: the later wins).
  let i = 0;
  while (i + 1 < points.length && points[i + 1].beat <= beat) i++;
  const a = points[i];
  const b = points[i + 1];
  const span = b.beat - a.beat;
  let t = span > 0 ? (beat - a.beat) / span : 1;
  if (a.curve) t = Math.pow(t, Math.pow(4, a.curve));
  return a.value + (b.value - a.value) * t;
}

/** Index of the point within `radius` px of (x, y), nearest first; -1 if none. */
export function hitPoint(
  points: readonly AutomationPoint[],
  x: number,
  y: number,
  toX: (beat: Beats) => number,
  toY: (v: number) => number,
  radius = 6,
): number {
  let best = -1;
  let bestD = radius * radius;
  points.forEach((p, i) => {
    const d = (toX(p.beat) - x) ** 2 + (toY(p.value) - y) ** 2;
    if (d <= bestD) {
      best = i;
      bestD = d;
    }
  });
  return best;
}

/** The points with one moved (kept between its neighbours in time, so the order holds). */
export function movePoint(points: readonly AutomationPoint[], i: number, beat: Beats, value: number): AutomationPoint[] {
  const lo = i > 0 ? points[i - 1].beat : 0;
  const hi = i < points.length - 1 ? points[i + 1].beat : Infinity;
  return points.map((p, j) => (j === i ? { ...p, beat: clamp(beat, lo, hi), value } : p));
}

/** The segment (index of its first point) a beat falls in, or -1 outside every segment. */
export function segmentAt(points: readonly AutomationPoint[], beat: Beats): number {
  for (let i = 0; i + 1 < points.length; i++) {
    if (beat >= points[i].beat && beat < points[i + 1].beat) return i;
  }
  return -1;
}

/**
 * The curve a vertical drag of `dy` px gives a segment that started at `curve`: dragging toward
 * the later point's side of the line bends it that way. Rising segments bend down for a positive
 * curve (slow start), so dragging down bends them that way; falling ones the reverse.
 */
export function dragCurve(curve: number, dy: number, rising: boolean, px = 80): number {
  const c = curve + (rising ? dy : -dy) / px;
  return Math.round(Math.max(-1, Math.min(1, c)) * 100) / 100;
}

/** Rounds what the UI sends, so the log reads cleanly. */
export function tidyPoint(p: AutomationPoint, r: LaneRange): AutomationPoint {
  const span = Math.abs(r.fromNorm(1) - r.fromNorm(0)) || 1;
  const digits = span >= 100 ? 1 : span >= 2 ? 2 : 3;
  const f = 10 ** digits;
  return { beat: Math.round(p.beat * 1e6) / 1e6, value: Math.round(p.value * f) / f, ...(p.curve ? { curve: p.curve } : {}) };
}

/** A row of the playlist: a track, one of its automation lanes, or the "automate…" row. */
export type DisplayRow =
  | { kind: "track"; track: Track; depth: number; children: number; trackRow: number }
  | { kind: "lane"; track: Track; depth: number; lane: AutomationLane; trackRow: number }
  | { kind: "add"; track: Track; depth: number; trackRow: number };

/**
 * The rows shown: each track, then (when its automation is open) its lanes in the order they
 * were made, then a row to add one.
 */
export function displayRows(
  rows: readonly TrackRow[],
  project: Pick<Project, "tracks"> & { automation?: AutomationLane[] },
  open: ReadonlySet<Id>,
): DisplayRow[] {
  const byTrack = new Map<Id, AutomationLane[]>();
  for (const l of project.automation ?? []) {
    const t = laneTrack(project, l.target);
    if (t == null) continue;
    if (!byTrack.has(t)) byTrack.set(t, []);
    byTrack.get(t)!.push(l);
  }
  const out: DisplayRow[] = [];
  rows.forEach((r, trackRow) => {
    out.push({ kind: "track", track: r.track, depth: r.depth, children: r.children, trackRow });
    if (!open.has(r.track.id)) return;
    for (const lane of byTrack.get(r.track.id) ?? []) out.push({ kind: "lane", track: r.track, depth: r.depth, lane, trackRow });
    out.push({ kind: "add", track: r.track, depth: r.depth, trackRow });
  });
  return out;
}

/** How many lanes each track has (for the header's badge). */
export function laneCounts(project: Pick<Project, "tracks"> & { automation?: AutomationLane[] }): Map<Id, number> {
  const out = new Map<Id, number>();
  for (const l of project.automation ?? []) {
    const t = laneTrack(project, l.target);
    if (t != null) out.set(t, (out.get(t) ?? 0) + 1);
  }
  return out;
}
