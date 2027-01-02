// A mixer insert's right-click menu: the rack's device menu (bypass, presets, reset, move,
// remove), plus "Open in the rack", with moves up and down the strip's chain.

import type { Command, Device, DeviceInfo } from "../../api/types";
import { noteEvent } from "../../components/taste";
import type { MenuEntry } from "../../overlays/ContextMenu/menu";
import { askSavePreset } from "../Presets/SavePreset";
import { matchingPreset, presetCommands, presetsOf, setParamsCommand } from "../DeviceRack/helpers";
import { deviceMenu } from "../DeviceRack/menus";

export function insertMenu(
  device: Device,
  info: DeviceInfo | undefined,
  index: number,
  count: number,
  run: (...cmds: Command[]) => void,
  open: () => void,
): MenuEntry[] {
  const presets = presetsOf(info);
  const moveTo = (values: Record<string, number>) => {
    const cmd = info && setParamsCommand(device, info, values);
    if (cmd) run(cmd);
  };
  const applyPreset = (name: string) => {
    if (!info) return;
    const preset = presets.find((p) => p.name === name) ?? null;
    const cmds = presetCommands(device, info, preset);
    if (cmds.length) run(...cmds);
    if (preset) noteEvent("preset_load", { device: device.id, kind: device.kind, preset: preset.name });
  };
  const current = info ? matchingPreset(device, info) : "";
  return deviceMenu({ device, info, isEffect: true, index, count, presets, current, vertical: true }, { run, applyPreset, moveTo, open, savePreset: () => askSavePreset(device) });
}
