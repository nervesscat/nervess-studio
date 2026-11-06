// The rack's keyboard actions as pure functions over its chain: which device comes before or
// after the selected one, and the command that moves, bypasses or re-presets it.

import type { Command, Device, DeviceInfo, Id } from "../../api/types";
import { matchingPreset, presetsOf, presetValues, setParamsCommand, stepPreset, type Chain } from "./helpers";

/** The chain's devices in rack order: instrument first, then the effects. */
export const rackOrder = (chain: Chain): Device[] => [...(chain.instrument ? [chain.instrument] : []), ...chain.effects];

/** The device `dir` steps from the selected one (the first when none of the chain is selected). */
export function neighbour(chain: Chain, selected: Id | null, dir: 1 | -1): Device | null {
  const all = rackOrder(chain);
  if (!all.length) return null;
  const i = all.findIndex((d) => d.id === selected);
  if (i < 0) return all[dir > 0 ? 0 : all.length - 1];
  return all[Math.max(0, Math.min(all.length - 1, i + dir))];
}

/** The selected device, when it is in this chain. */
export const selectedIn = (chain: Chain, selected: Id | null): Device | null => rackOrder(chain).find((d) => d.id === selected) ?? null;

/** An effect one place earlier or later; null for the instrument or at either end. */
export function moveCommand(chain: Chain, device: Id, dir: 1 | -1): Command | null {
  const i = chain.effects.findIndex((d) => d.id === device);
  const to = i + dir;
  if (i < 0 || to < 0 || to >= chain.effects.length) return null;
  return { type: "move_effect", device, index: to };
}

export const bypassCommand = (d: Device): Command => ({ type: "set_bypass", device: d.id, bypass: !d.bypass });

/** The previous or next preset as one set_params, and its name (for the preset_browse event). */
export function presetStep(d: Device, info: DeviceInfo | undefined, dir: 1 | -1): { command: Command; preset: string } | null {
  if (!info) return null;
  const presets = presetsOf(info);
  const next = stepPreset(presets, matchingPreset(d, info), dir);
  if (!next) return null;
  const command = setParamsCommand(d, info, presetValues(info, next));
  return command ? { command, preset: next.name } : null;
}
