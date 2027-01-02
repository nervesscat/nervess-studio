// Pure helpers for the device rack: where a device lives, grouped params, presets as commands.

import type { Command, Device, DeviceInfo, DeviceInfoWithPresets, Id, ParamInfo, Project } from "../../api/types";
import { userPresetsOf } from "../../lib/userPresets";

/** A preset with its params as a map (the API may send `[id, value]` pairs). */
export interface Preset {
  name: string;
  tags: string[];
  params: Record<string, number>;
  /** One the user saved: with what the device held besides its knobs. */
  data?: Record<string, string>;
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

/** The device's presets: the user's own first, then the factory's. */
export function presetsOf(info: DeviceInfo | undefined): Preset[] {
  if (!info) return [];
  const yours = userPresetsOf(info.kind).map((p) => ({ name: p.name, tags: p.tags, params: p.params, data: p.data }));
  const taken = new Set(yours.map((p) => p.name));
  // A factory preset with the name of one of yours steps aside, so a name means one sound.
  return [...yours, ...factoryPresetsOf(info).filter((p) => !taken.has(p.name))];
}

export function factoryPresetsOf(info: DeviceInfo | undefined): Preset[] {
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

/** What loads a preset (null: the defaults) on a device, as few commands as it takes. */
export function presetCommands(device: Device, info: DeviceInfo, preset: Preset | null): Command[] {
  const params = setParamsCommand(device, info, presetValues(info, preset));
  const out: Command[] = params ? [params] : [];
  if (preset?.data) {
    const now = device.data ?? {};
    for (const [key, value] of Object.entries(preset.data)) if (now[key] !== value) out.push({ type: "set_device_data", device: device.id, key, value });
    for (const key of Object.keys(now)) if (now[key] !== "" && !(key in preset.data)) out.push({ type: "set_device_data", device: device.id, key, value: "" });
  }
  return out;
}

/** The preset the device's params match exactly, if any ("" when edited or none). */
export function matchingPreset(device: Device, info: DeviceInfo): string {
  for (const pr of presetsOf(info)) {
    const v = presetValues(info, pr);
    if (info.params.every((p) => same(v[p.id], paramValue(device, p))) && (!pr.data || presetCommands(device, info, pr).length === 0)) return pr.name;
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

/** Params left alone by "randomise": levels that could blast the speakers. */
const KEEP = /(volume|level|gain|output|master|mix)$/i;

/** Random values for every param (choices and toggles pick a step), keeping output levels. */
export function randomValues(info: DeviceInfo, current: Device, rand: () => number = Math.random): Record<string, number> {
  const out: Record<string, number> = {};
  for (const p of info.params) {
    if (KEEP.test(p.id) || KEEP.test(p.name)) {
      out[p.id] = paramValue(current, p);
      continue;
    }
    const t = rand();
    if (p.unit === "choice" || p.unit === "toggle") out[p.id] = Math.min(p.max, p.min + Math.floor(t * (p.max - p.min + 1)));
    else if (p.unit === "hz" && p.min > 0) out[p.id] = p.min * Math.pow(p.max / p.min, t);
    else out[p.id] = p.min + t * (p.max - p.min);
  }
  return out;
}

/** The preset `dir` steps away from `current` (wrapping), or the first/last when none matches. */
export function stepPreset(presets: readonly Preset[], current: string, dir: 1 | -1): Preset | null {
  if (!presets.length) return null;
  const i = presets.findIndex((p) => p.name === current);
  if (i < 0) return dir > 0 ? presets[0] : presets[presets.length - 1];
  return presets[(i + dir + presets.length) % presets.length];
}

/** A/B compare for one device: two param snapshots, one of them live on the device. */
export interface AbState {
  active: "a" | "b";
  a: Record<string, number> | null;
  b: Record<string, number> | null;
}

export const emptyAb = (): AbState => ({ active: "a", a: null, b: null });

/** The device's value for every param its info describes. */
export function snapshotParams(device: Device, info: DeviceInfo): Record<string, number> {
  return Object.fromEntries(info.params.map((p) => [p.id, paramValue(device, p)]));
}

/**
 * The state as it is heard: an undo (or redo) of a switch brings the other slot's settings back to
 * the device, so that slot is the one that is on. Left as it was, the letter lied and the next
 * switch wrote the one slot's settings over the other's.
 */
export function abHeard(ab: AbState, device: Device, info: DeviceInfo | undefined): AbState {
  const other = ab.active === "a" ? "b" : "a";
  const [on, off] = [ab[ab.active], ab[other]];
  if (!info || !on || !off) return ab;
  const live = snapshotParams(device, info);
  const same = (slot: Record<string, number>) => info.params.every((p) => slot[p.id] === live[p.id]);
  return same(off) && !same(on) ? { ...ab, active: other } : ab;
}

/**
 * Switch to the other slot: the live params go into the active slot, the other slot's
 * params become the device's (an empty slot starts as a copy, so nothing changes).
 * Returns the new state and the one command to run (`null` when nothing differs).
 */
export function abSwitch(ab: AbState, device: Device, info: DeviceInfo): { ab: AbState; command: Command | null } {
  const live = snapshotParams(device, info);
  const other = ab.active === "a" ? "b" : "a";
  const target = ab[other] ?? live;
  const next: AbState = { ...ab, [ab.active]: live, [other]: target, active: other };
  return { ab: next, command: setParamsCommand(device, info, target) };
}

/** Copy A into B (A is the live params when A is active); applies them when B is active. */
export function abCopyAToB(ab: AbState, device: Device, info: DeviceInfo): { ab: AbState; command: Command | null } {
  const live = snapshotParams(device, info);
  const a = ab.active === "a" ? live : (ab.a ?? live);
  return { ab: { ...ab, a, b: { ...a } }, command: ab.active === "b" ? setParamsCommand(device, info, a) : null };
}

/** Whether the device's value for `p` differs from its `DeviceInfo` default. */
export const isChanged = (device: Device, p: ParamInfo): boolean => !same(paramValue(device, p), p.default);

/** The defaults of `params` (to move just those back with one `SetParams`). */
export const defaultsOf = (params: readonly ParamInfo[]): Record<string, number> => Object.fromEntries(params.map((p) => [p.id, p.default]));

/**
 * Groups narrowed to the params matching `query`: every whitespace-separated term must
 * appear (case-insensitively) in the param's name, id or group. Empty groups are dropped;
 * a blank query keeps everything.
 */
export function filterGroups(groups: readonly ParamGroup[], query: string): ParamGroup[] {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!terms.length) return [...groups];
  return groups
    .map((g) => ({
      name: g.name,
      params: g.params.filter((p) => {
        const hay = `${p.name} ${p.id} ${g.name}`.toLowerCase();
        return terms.every((t) => hay.includes(t));
      }),
    }))
    .filter((g) => g.params.length > 0);
}

/** A third-party plugin device (`clap:<id>`, `vst3:<id>`): it may have an editor of its own. */
export function isHostedKind(kind: string): boolean {
  return /^(clap|vst3):./.test(kind);
}

/** Why a plugin's own window did not open, and what to do instead. */
export const editorTrouble = (name: string, error: string): string =>
  /has no editor/i.test(error) ? `${name} has no window of its own. Its controls are on its card here.` : `${name}'s window did not open: ${error}`;
