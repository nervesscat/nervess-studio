// Pure helpers for the device rack: where a device lives, grouped params, presets as commands.

import type { Command, Device, DeviceInfo, DeviceInfoWithPresets, Id, ParamInfo, Project } from "../../api/types";

/** A preset with its params as a map (the API may send `[id, value]` pairs). */
export interface Preset {
  name: string;
  tags: string[];
  params: Record<string, number>;
}

/** The chain a rack shows: a track's, or the master bus (`track: null`). */
export interface Chain {
  track: Id | null;
  name: string;
  color: string;
  instrument: Device | null;
  /** Instrument tracks can hold an instrument; audio tracks and master cannot. */
  canHoldInstrument: boolean;
  effects: Device[];
}

export function chainOf(project: Project, track: Id | null): Chain | null {
  if (track === null) {
    return { track: null, name: "Master", color: "var(--muted)", instrument: null, canHoldInstrument: false, effects: project.master.effects };
  }
  const t = project.tracks.find((x) => x.id === track);
  if (!t) return null;
  return {
    track: t.id,
    name: t.name,
    color: t.color,
    instrument: t.instrument,
    canHoldInstrument: t.kind === "instrument",
    effects: t.bus.effects,
  };
}

/** The track holding `device` (`null` = master), or `undefined` when no chain has it. */
export function ownerOf(project: Project, device: Id): Id | null | undefined {
  if (project.master.effects.some((d) => d.id === device)) return null;
  for (const t of project.tracks) {
    if (t.instrument?.id === device || t.bus.effects.some((d) => d.id === device)) return t.id;
  }
  return undefined;
}

export interface ParamGroup {
  name: string;
  params: ParamInfo[];
}

/** Params grouped by `group`, groups in first-seen order, params in their own order. */
export function groupParams(params: readonly ParamInfo[]): ParamGroup[] {
  const groups: ParamGroup[] = [];
  for (const p of params) {
    const name = p.group || "";
    let g = groups.find((x) => x.name === name);
    if (!g) groups.push((g = { name, params: [] }));
    g.params.push(p);
  }
  return groups;
}

export const paramValue = (device: Device, p: ParamInfo): number => device.params[p.id] ?? p.default;

export function presetsOf(info: DeviceInfo | undefined): Preset[] {
  return ((info as DeviceInfoWithPresets | undefined)?.presets ?? []).map((p) => ({
    name: p.name,
    tags: p.tags ?? [],
    params: Array.isArray(p.params) ? Object.fromEntries(p.params) : p.params,
  }));
}

/** Every param's value once `preset` is applied: the preset's, or the default for the rest. */
export function presetValues(info: DeviceInfo, preset: Preset | null): Record<string, number> {
  const out: Record<string, number> = {};
  for (const p of info.params) out[p.id] = preset?.params[p.id] ?? p.default;
  return out;
}

const same = (a: number, b: number) => Math.abs(a - b) <= 1e-4 * Math.max(1, Math.abs(a), Math.abs(b));

/** One `SetParams` that moves `device` to `target`, listing only the params that change. */
export function setParamsCommand(device: Device, info: DeviceInfo, target: Record<string, number>): Command | null {
  const params: Record<string, number> = {};
  for (const p of info.params) {
    const v = target[p.id];
    if (v !== undefined && !same(v, paramValue(device, p))) params[p.id] = v;
  }
  return Object.keys(params).length ? { type: "set_params", device: device.id, params } : null;
}

/** The preset the device's params match exactly, if any ("" when edited or none). */
export function matchingPreset(device: Device, info: DeviceInfo): string {
  for (const pr of presetsOf(info)) {
    const v = presetValues(info, pr);
    if (info.params.every((p) => same(v[p.id], paramValue(device, p)))) return pr.name;
  }
  return "";
}

/** Effects (or instruments) by category, categories and names sorted. */
export function byCategory(devices: readonly DeviceInfo[], role: DeviceInfo["role"]): [string, DeviceInfo[]][] {
  const map = new Map<string, DeviceInfo[]>();
  for (const d of devices) {
    if (d.role !== role) continue;
    const c = d.category || "Other";
    map.set(c, [...(map.get(c) ?? []), d]);
  }
  return [...map.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([c, ds]) => [c, ds.sort((a, b) => a.name.localeCompare(b.name))]);
}
