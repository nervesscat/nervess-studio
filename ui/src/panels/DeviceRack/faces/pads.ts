// The drum sampler's pad editor model: pads from the device's "Pad <n>" param groups, the
// MPC-style 4×4 order they sit in, what each pad plays (its `pad.<n>` data, else its factory
// sound) and the commands a drop or a clear sends. Pure functions; the face renders them.

import { soundName } from "../../../lib/soundName";
import type { Command, Device, Id, ParamInfo } from "../../../api/types";
import { groupParams } from "../helpers";

export interface SamplerPad {
  /** 1-based pad number, from its group's name ("Pad 3"). */
  n: number;
  /** The param group ("Pad 3"). */
  group: string;
  /** The note that plays it. */
  note: number;
  /** Every param of the pad, in the order the device describes them. */
  params: ParamInfo[];
  /** Its factory sound (or source) choice and choke group choice, when the device has them. */
  sound?: ParamInfo;
  choke?: ParamInfo;
}

const PAD_GROUP = /^pad\s*(\d+)$/i;

/**
 * Pads from the "Pad <n>" groups. The note is the layout hint's for the group, else
 * `firstNote + n - 1` (GM drums start at 36).
 */
export function samplerPads(params: readonly ParamInfo[], padNotes: Record<string, number[]> = {}, firstNote = 36): SamplerPad[] {
  const pads: SamplerPad[] = [];
  for (const g of groupParams(params)) {
    const m = PAD_GROUP.exec(g.name.trim());
    if (!m) continue;
    const n = Number(m[1]);
    const prefixed = (suffix: string) => g.params.find((p) => p.id.endsWith(`_${suffix}`) && p.unit === "choice");
    pads.push({
      n,
      group: g.name,
      note: padNotes[g.name]?.[0] ?? firstNote + n - 1,
      params: g.params,
      sound: prefixed("sound") ?? prefixed("source"),
      choke: prefixed("choke"),
    });
  }
  return pads.sort((a, b) => a.n - b.n);
}

/** Params outside the pad groups (kit tune, velocity, retro, gain). */
export const padGlobals = (params: readonly ParamInfo[]): ParamInfo[] =>
  groupParams(params)
    .filter((g) => !PAD_GROUP.test(g.name.trim()))
    .flatMap((g) => g.params);

/**
 * Pads in grid order, rows top to bottom, `cols` a row: like an MPC, pad 1 is bottom left and
 * the numbers climb left to right, then upward.
 */
export function mpcOrder<T>(pads: readonly T[], cols = 4): T[] {
  const rows: T[][] = [];
  for (let i = 0; i < pads.length; i += cols) rows.push(pads.slice(i, i + cols));
  return rows.reverse().flat();
}

/** "kick" for "/kits/808/kick.wav" or "C:\\kits\\kick.wav". */
export const baseName = soundName;

/** A sample's file, without the folders it is in. */
export const fileName = (path: string): string => path.split(/[\\/]/).pop() ?? path;

const AUDIO = /\.(wav|flac|aiff?|ogg|mp3)$/i;

/** A path without an audio file's extension (or ending in a slash) is taken for a folder. */
export const isFolderPath = (path: string): boolean => !path.startsWith("factory:") && (/[\\/]$/.test(path) || !AUDIO.test(path));

export interface PadSource {
  /** What the pad shows. */
  label: string;
  /** Where it comes from: its own sample, a factory drum named in data, the kit, or its Sound param. */
  from: "sample" | "factory" | "kit" | "sound";
}

/** What a pad plays: its `pad.<n>` data wins, then the kit folder, then the factory Sound. */
export function padSource(pad: SamplerPad, data: Record<string, string> | undefined, soundValue: number | undefined): PadSource {
  const own = data?.[`pad.${pad.n}`] ?? "";
  if (own.startsWith("factory:")) return { label: own.slice("factory:".length), from: "factory" };
  if (own) return { label: baseName(own), from: "sample" };
  const sound = pad.sound && soundValue !== undefined ? pad.sound.choices[Math.round(soundValue)] : undefined;
  if (data?.kit) return { label: sound ?? "Kit", from: "kit" };
  return { label: sound ?? pad.group, from: "sound" };
}

/** The choke group's label ("None", "1".."8"), or "" when the device has none. */
export const chokeLabel = (pad: SamplerPad, value: number | undefined): string =>
  pad.choke && value !== undefined ? pad.choke.choices[Math.round(value)] ?? "" : "";

/**
 * The commands for paths dropped on pad `n`: a folder becomes the `kit`; files fill pad n and
 * the pads after it (one `set_device_data` each, sent as one batch). Nothing past the last pad.
 */
export function dropCommands(device: Pick<Device, "id">, n: number, paths: readonly string[], padCount = 16): Command[] {
  const folder = paths.find(isFolderPath);
  if (folder !== undefined && paths.length === 1) return [dataCommand(device.id, "kit", folder)];
  return paths
    .filter((p) => !isFolderPath(p))
    .slice(0, Math.max(0, padCount - n + 1))
    .map((p, i) => dataCommand(device.id, `pad.${n + i}`, p));
}

export const dataCommand = (device: Id, key: string, value: string): Command => ({ type: "set_device_data", device, key, value });
