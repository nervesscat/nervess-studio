// Automation, as pure functions shared by the playlist's lanes and the piano roll's lane: which
// targets a track offers (volume, pan, its sends, every param of its instrument and effects), the lane for
// one, how its values map to a lane's height, and the commands an edit sends. Lanes live in
// arrangement time; the piano roll shows them in the clip's time (beat 0 = the clip's start).

import type { AutomationLane, AutomationPoint, AutomationTarget, Beats, Bus, Command, CurveShape, DeviceInfo, Project, Track } from "../api/types";
import { dbToFader, FADER_MAX_DB, faderToDb, formatDb, formatPan, formatValue, fromNorm, parseDb, parsePan, parseValue, SILENT_DB, toNorm, type ScaleParam } from "../components";

export interface LaneTarget {
  /** Stable key for the target picker. */
  key: string;
  label: string;
  /** In a list: the heading it stands under (the track's own controls, or its device) and its name there. */
  group: string;
  short: string;
  target: AutomationTarget;
  /** Value ↔ 0..1 height, and its readout. */
  toNorm: (v: number) => number;
  fromNorm: (n: number) => number;
  format: (v: number) => string;
  /** Typed text as a value, in the unit the readout has at `shown`; null when it cannot be read. */
  parse: (text: string, shown: number) => number | null;
  /** The target's value when it has no lane (where a new lane starts). */
  current: number;
}

export const targetKey = (t: AutomationTarget): string => {
  switch (t.type) {
    case "track_volume":
      return `vol:${t.track}`;
    case "track_pan":
      return `pan:${t.track}`;
    case "master_volume":
      return "master";
    case "device_param":
      return `dev:${t.device}:${t.param}`;
    case "send_level":
      return `send:${t.track}:${t.target}`;
  }
};

const parseLevel = (text: string) => {
  const db = parseDb(text);
  return db === null ? null : Math.min(FADER_MAX_DB, db);
};
const volumeScale = { toNorm: dbToFader, fromNorm: (n: number) => Math.max(SILENT_DB, faderToDb(n)), format: formatDb, parse: parseLevel };

/** Volume, pan, each send (in dB, named by its return from `tracks`), then each device's params
 * (instrument first, then the chain in order). */
export function laneTargets(track: Track, infos: readonly DeviceInfo[], tracks: readonly Track[] = []): LaneTarget[] {
  const vol: AutomationTarget = { type: "track_volume", track: track.id };
  const pan: AutomationTarget = { type: "track_pan", track: track.id };
  const out: LaneTarget[] = [
    { key: targetKey(vol), label: "Volume", group: "Track", short: "Volume", target: vol, ...volumeScale, current: track.bus.volume_db },
    { key: targetKey(pan), label: "Pan", group: "Track", short: "Pan", target: pan, toNorm: (v) => (v + 1) / 2, fromNorm: (n) => n * 2 - 1, format: formatPan, parse: parsePan, current: track.bus.pan },
  ];
  for (const send of track.sends ?? []) {
    const target: AutomationTarget = { type: "send_level", track: track.id, target: send.target };
    const name = tracks.find((t) => t.id === send.target)?.name ?? `track ${send.target}`;
    out.push({ key: targetKey(target), label: `Send → ${name}`, group: "Track", short: `Send → ${name}`, target, ...volumeScale, current: send.level_db });
  }
  const devices = [...(track.instrument ? [track.instrument] : []), ...track.bus.effects];
  out.push(...deviceTargets(devices, infos));
  return out;
}

/** The master's volume, then the params of its effects. */
export function masterTargets(master: Bus, infos: readonly DeviceInfo[]): LaneTarget[] {
  const vol: AutomationTarget = { type: "master_volume" };
  return [{ key: targetKey(vol), label: "Volume", group: "Master", short: "Volume", target: vol, ...volumeScale, current: master.volume_db }, ...deviceTargets(master.effects, infos)];
}

function deviceTargets(devices: Track["bus"]["effects"], infos: readonly DeviceInfo[]): LaneTarget[] {
  const out: LaneTarget[] = [];
  const names = new Map<string, number>();
  for (const d of devices) {
    const info = infos.find((i) => i.kind === d.kind);
    if (!info) continue;
    const name = info.name === d.name || !d.name || d.name === d.kind ? info.name : d.name;
    // A second one of the same name is told apart by its number.
    const same = (names.get(name) ?? 0) + 1;
    names.set(name, same);
    const device = same > 1 ? `${name} ${same}` : name;
    for (const p of info.params) {
      const target: AutomationTarget = { type: "device_param", device: d.id, param: p.id };
      const scale: ScaleParam = p;
      out.push({
        key: targetKey(target),
        label: `${device}: ${p.group ? `${p.group} ` : ""}${p.name}`,
        group: device,
        short: `${p.group ? `${p.group} ` : ""}${p.name}`,
        target,
        toNorm: (v) => toNorm(v, scale),
        fromNorm: (n) => fromNorm(n, scale),
        format: (v) => formatValue(v, p.unit, p.choices),
        parse: (text, shown) => parseValue(text, scale, shown),
        current: d.params[p.id] ?? p.default,
      });
    }
  }
  return out;
}

const sameTarget = (a: AutomationTarget, b: AutomationTarget) => targetKey(a) === targetKey(b);

export const laneOf = (project: Project, target: AutomationTarget): AutomationLane | null =>
  (project.automation ?? []).find((l) => sameTarget(l.target, target)) ?? null;

/** Targets of this track that already have lanes (shown first in the picker, marked). */
export const automatedKeys = (project: Project, targets: readonly LaneTarget[]): Set<string> =>
  new Set(targets.filter((t) => laneOf(project, t.target)).map((t) => t.key));

/** The lane's value at an arrangement beat: held outside the points, curved between them. */
export function valueAt(points: readonly AutomationPoint[], beat: Beats, fallback: number): number {
  if (!points.length) return fallback;
  if (beat <= points[0].beat) return points[0].value;
  const last = points[points.length - 1];
  if (beat >= last.beat) return last.value;
  let i = 1;
  while (points[i].beat < beat) i++;
  const a = points[i - 1];
  const b = points[i];
  const t = b.beat > a.beat ? (beat - a.beat) / (b.beat - a.beat) : 1;
  if (t >= 1) return b.value;
  return a.value + (b.value - a.value) * ease(a.shape ?? "linear", a.curve ?? 0, t);
}

/** Segment shapes, in menu order, with their names. */
export const SEGMENT_SHAPES: readonly { shape: CurveShape; label: string }[] = [
  { shape: "linear", label: "Linear" },
  { shape: "exponential", label: "Exponential" },
  { shape: "s_curve", label: "S-curve" },
  { shape: "step", label: "Step" },
  { shape: "bezier", label: "Bezier" },
];

/**
 * Where `t` (0..1 through a segment) sits between its values, for a shape and its tension
 * `curve` (-1..1): exactly studio-core's `CurveShape::ease`, which the engine plays.
 */
export function ease(shape: CurveShape, curve: number, t: number): number {
  t = Math.max(0, Math.min(1, t));
  switch (shape) {
    case "exponential": {
      const k = 5 * Math.pow(2, curve);
      return (1 - Math.exp(-k * t)) / (1 - Math.exp(-k));
    }
    case "s_curve": {
      const p = 2 * Math.pow(2, curve);
      const a = Math.pow(t, p);
      const b = Math.pow(1 - t, p);
      return a + b === 0 ? t : a / (a + b);
    }
    case "step":
      return 0;
    case "bezier": {
      const c1 = (1 - curve) / 3;
      const c2 = (2 + curve) / 3;
      const u = 1 - t;
      return 3 * u * u * t * c1 + 3 * u * t * t * c2 + t * t * t;
    }
    default:
      return curve ? Math.pow(t, Math.pow(4, curve)) : t;
  }
}

/** The lane with point `index`'s segment (to the next point) given `shape`. */
export function setShape(lane: AutomationLane, index: number, shape: CurveShape): Command {
  const points = lane.points.map((p, i) => (i === index ? clean({ ...p, shape }) : p));
  return { type: "set_automation_points", lane: lane.id, points };
}

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;
const sorted = (ps: AutomationPoint[]) => [...ps].sort((a, b) => a.beat - b.beat);
const clean = (p: AutomationPoint): AutomationPoint => ({
  beat: tidy(p.beat),
  value: p.value,
  ...(p.curve ? { curve: p.curve } : {}),
  ...(p.shape && p.shape !== "linear" ? { shape: p.shape } : {}),
});

/** A new point: a lane for the target with it, or the point added to the lane. */
export function addPoint(lane: AutomationLane | null, target: AutomationTarget, point: AutomationPoint): Command {
  if (!lane) return { type: "add_automation_lane", target, points: [clean(point)] };
  return { type: "add_automation_point", lane: lane.id, point: clean(point) };
}

/** The lane with point `index` moved (it may pass its neighbours: the points are re-sorted). */
export function movePoint(lane: AutomationLane, index: number, to: AutomationPoint): Command {
  const points = lane.points.map((p, i) => (i === index ? clean({ ...p, ...to }) : p));
  return { type: "set_automation_points", lane: lane.id, points: sorted(points) };
}

/** The lane without point `index` (the lane goes when its last point does). */
export function removePoint(lane: AutomationLane, index: number): Command {
  if (lane.points.length <= 1) return { type: "remove_automation_lane", lane: lane.id };
  return { type: "set_automation_points", lane: lane.id, points: lane.points.filter((_, i) => i !== index) };
}

/** Points inside the clip's span, with their index in the lane, in clip time. */
export function pointsInClip(lane: AutomationLane | null, clipStart: Beats, clipLength: Beats): { index: number; beat: Beats; value: number }[] {
  if (!lane) return [];
  return lane.points
    .map((p, index) => ({ index, beat: p.beat - clipStart, value: p.value }))
    .filter((p) => p.beat >= -1e-9 && p.beat <= clipLength + 1e-9);
}

/** The target a lane automates, with its track (null for the master), or null if it is gone. */
export function describeLane(project: Project, infos: readonly DeviceInfo[], lane: AutomationLane): { track: Track | null; target: LaneTarget } | null {
  const key = targetKey(lane.target);
  const m = masterTargets(project.master, infos).find((t) => t.key === key);
  if (m) return { track: null, target: m };
  for (const track of project.tracks) {
    const t = laneTargets(track, infos, project.tracks).find((x) => x.key === key);
    if (t) return { track, target: t };
  }
  return null;
}

/** Lanes of one track (null: the master), in the order its targets are listed. */
export function lanesOf(project: Project, infos: readonly DeviceInfo[], track: Track | null): { lane: AutomationLane; target: LaneTarget }[] {
  const targets = track ? laneTargets(track, infos, project.tracks) : masterTargets(project.master, infos);
  return targets.flatMap((target) => {
    const lane = laneOf(project, target.target);
    return lane ? [{ lane, target }] : [];
  });
}

/** The lane with point `index`'s segment (to the next point) bent to `curve` (-1..1). */
export function setCurve(lane: AutomationLane, index: number, curve: number): Command {
  const c = Math.max(-1, Math.min(1, Math.round(curve * 100) / 100));
  const points = lane.points.map((p, i) => (i === index ? clean({ ...p, curve: Math.abs(c) < 0.02 ? 0 : c }) : p));
  return { type: "set_automation_points", lane: lane.id, points };
}

/**
 * A segment's curve after a vertical drag of `dy` px (up = negative): dragging the line up
 * bows it up (a rise arrives early, a fall stays high), whichever way the segment goes.
 */
export function curveFromDrag(start: number, dy: number, rising: boolean, px = 80): number {
  const d = (-dy / px) * (rising ? -1 : 1);
  return Math.max(-1, Math.min(1, start + d));
}

/** The index of the segment (a point and the next) under an arrangement beat, or -1. */
export function segmentAt(points: readonly AutomationPoint[], beat: Beats): number {
  for (let i = 0; i + 1 < points.length; i++) if (beat > points[i].beat && beat < points[i + 1].beat) return i;
  return -1;
}

/** Points copied from `from..to`, with beats relative to `from`. */
export function copyRange(lane: AutomationLane | null, from: Beats, to: Beats): AutomationPoint[] {
  if (!lane) return [];
  return lane.points.filter((p) => p.beat >= from - 1e-9 && p.beat <= to + 1e-9).map((p) => clean({ ...p, beat: p.beat - from }));
}

/**
 * Copied points pasted at `at`: they replace what the lane had over the pasted span, as one
 * command (a new lane when the target has none).
 */
export function pastePoints(lane: AutomationLane | null, target: AutomationTarget, copied: readonly AutomationPoint[], at: Beats): Command | null {
  if (!copied.length) return null;
  const moved = copied.map((p) => clean({ ...p, beat: Math.max(0, p.beat + at) }));
  if (!lane) return { type: "add_automation_lane", target, points: sorted(moved) };
  const lo = moved[0].beat;
  const hi = moved[moved.length - 1].beat;
  const kept = lane.points.filter((p) => p.beat < lo - 1e-9 || p.beat > hi + 1e-9);
  return { type: "set_automation_points", lane: lane.id, points: sorted([...kept, ...moved]) };
}

/** The lane without the points in `from..to` (the lane stays, so its target keeps its place). */
export function removeRange(lane: AutomationLane, from: Beats, to: Beats): Command {
  return { type: "remove_automation_points", lane: lane.id, from: Math.min(from, to), to: Math.max(from, to) };
}

/**
 * A recorded move ("write"): the samples `(beat, value)` taken while a control moved, thinned
 * to the points needed to draw them within `tolerance` (in 0..1 of the lane's height), and
 * written over the span they cover as one command.
 */
export function writePoints(
  lane: AutomationLane | null,
  target: LaneTarget,
  samples: readonly { beat: Beats; value: number }[],
  tolerance = 0.01,
): Command | null {
  const s = [...samples].sort((a, b) => a.beat - b.beat);
  if (!s.length) return null;
  const keep = thin(s, (v) => target.toNorm(v), tolerance);
  const pts = keep.map((p) => ({ beat: p.beat, value: p.value }));
  return pastePoints(lane, target.target, pts.map((p) => ({ ...p, beat: p.beat - pts[0].beat })), pts[0].beat);
}

/** Ramer-Douglas-Peucker on (beat, norm(value)), keeping the first and last sample. */
function thin<T extends { beat: Beats; value: number }>(s: readonly T[], norm: (v: number) => number, tol: number): T[] {
  if (s.length <= 2) return [...s];
  const keep = new Array<boolean>(s.length).fill(false);
  keep[0] = keep[s.length - 1] = true;
  const stack: [number, number][] = [[0, s.length - 1]];
  while (stack.length) {
    const [a, b] = stack.pop()!;
    let worst = -1;
    let at = -1;
    for (let i = a + 1; i < b; i++) {
      const t = (s[i].beat - s[a].beat) / (s[b].beat - s[a].beat || 1);
      const line = norm(s[a].value) + (norm(s[b].value) - norm(s[a].value)) * t;
      const d = Math.abs(norm(s[i].value) - line);
      if (d > worst) {
        worst = d;
        at = i;
      }
    }
    if (at >= 0 && worst > tol) {
      keep[at] = true;
      stack.push([a, at], [at, b]);
    }
  }
  return s.filter((_, i) => keep[i]);
}

/**
 * Whether a press is the second of a double click: the one before it has just made a point here,
 * which may not be on screen yet, so this one must not make another on top of it.
 */
export function secondPress(last: { current: { x: number; y: number; at: number } | null }, x: number, y: number, now = performance.now()): boolean {
  const l = last.current;
  last.current = { x, y, at: now };
  return !!l && now - l.at < 450 && Math.hypot(x - l.x, y - l.y) < 6;
}
