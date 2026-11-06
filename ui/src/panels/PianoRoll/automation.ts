// The piano roll's automation lane, as pure functions: which targets the clip's track offers
// (volume, pan, every param of its instrument and effects), the lane for one, how its values
// map to the lane's height, and the commands an edit sends. Lanes live in arrangement time;
// the piano roll shows them in the clip's time (beat 0 = the clip's start).

import type { AutomationLane, AutomationPoint, AutomationTarget, Beats, Command, DeviceInfo, Project, Track } from "../../api/types";
import { dbToFader, faderToDb, formatDb, formatPan, formatValue, fromNorm, SILENT_DB, toNorm, type ScaleParam } from "../../components";

export interface LaneTarget {
  /** Stable key for the target picker. */
  key: string;
  label: string;
  target: AutomationTarget;
  /** Value ↔ 0..1 height, and its readout. */
  toNorm: (v: number) => number;
  fromNorm: (n: number) => number;
  format: (v: number) => string;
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
  }
};

/** Volume, pan, then each device's params (instrument first, then the chain in order). */
export function laneTargets(track: Track, infos: readonly DeviceInfo[]): LaneTarget[] {
  const vol: AutomationTarget = { type: "track_volume", track: track.id };
  const pan: AutomationTarget = { type: "track_pan", track: track.id };
  const out: LaneTarget[] = [
    { key: targetKey(vol), label: "Volume", target: vol, toNorm: dbToFader, fromNorm: (n) => Math.max(SILENT_DB, faderToDb(n)), format: formatDb, current: track.bus.volume_db },
    { key: targetKey(pan), label: "Pan", target: pan, toNorm: (v) => (v + 1) / 2, fromNorm: (n) => n * 2 - 1, format: formatPan, current: track.bus.pan },
  ];
  const devices = [...(track.instrument ? [track.instrument] : []), ...track.bus.effects];
  for (const d of devices) {
    const info = infos.find((i) => i.kind === d.kind);
    if (!info) continue;
    const device = info.name === d.name || !d.name || d.name === d.kind ? info.name : d.name;
    for (const p of info.params) {
      const target: AutomationTarget = { type: "device_param", device: d.id, param: p.id };
      const scale: ScaleParam = p;
      out.push({
        key: targetKey(target),
        label: `${device}: ${p.group ? `${p.group} ` : ""}${p.name}`,
        target,
        toNorm: (v) => toNorm(v, scale),
        fromNorm: (n) => fromNorm(n, scale),
        format: (v) => formatValue(v, p.unit, p.choices),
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
  let t = b.beat > a.beat ? (beat - a.beat) / (b.beat - a.beat) : 1;
  if (a.curve) t = Math.pow(t, Math.pow(4, a.curve));
  return a.value + (b.value - a.value) * t;
}

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;
const sorted = (ps: AutomationPoint[]) => [...ps].sort((a, b) => a.beat - b.beat);
const clean = (p: AutomationPoint): AutomationPoint => (p.curve ? { beat: tidy(p.beat), value: p.value, curve: p.curve } : { beat: tidy(p.beat), value: p.value });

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
