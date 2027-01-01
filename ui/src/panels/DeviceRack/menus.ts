// The device card's context menu (right-click on its header). Pure: edits are commands for
// `run`, preset loads go through the card's own `applyPreset` (which logs them).

import type { Command, Device, DeviceInfo } from "../../api/types";
import { SEPARATOR, tidyEntries, type MenuEntry } from "../../overlays/ContextMenu/menu";
import { presetValues, randomValues, type Preset } from "./helpers";

export interface DeviceMenuDeps {
  run: (...cmds: Command[]) => void;
  /** Loads a preset by name ("" = init). */
  applyPreset: (name: string) => void;
  /** Moves every param to these values (one set_params). */
  moveTo: (values: Record<string, number>) => void;
  /** Asks for a name and saves the device as it is now. */
  savePreset?: () => void;
  /** Where the device is not shown in full (a mixer insert): opens it in the rack. */
  open?: () => void;
}

export interface DeviceMenuCtx {
  device: Device;
  info: DeviceInfo | undefined;
  /** Effects can move in their chain; `index` of `count`. */
  isEffect: boolean;
  index: number;
  count: number;
  presets: Preset[];
  /** The preset the device matches ("" = none). */
  current: string;
  /** The chain runs top to bottom (the mixer): Move up / down instead of left / right. */
  vertical?: boolean;
}

export function deviceMenu(c: DeviceMenuCtx, d: DeviceMenuDeps): MenuEntry[] {
  const { device, info } = c;
  return tidyEntries([
    d.open && { label: "Open in the rack", run: d.open },
    d.open && SEPARATOR,
    { label: "Bypass", checked: device.bypass, run: () => d.run({ type: "set_bypass", device: device.id, bypass: !device.bypass }) },
    SEPARATOR,
    c.presets.length > 0 && {
      label: "Presets",
      items: c.presets.map((p) => ({ label: p.name, checked: p.name === c.current, run: () => d.applyPreset(p.name) })),
    },
    info && d.savePreset && { label: "Save as preset…", run: d.savePreset },
    info && { label: "Reset to defaults", run: () => d.moveTo(presetValues(info, null)) },
    info && { label: "Randomise", run: () => d.moveTo(randomValues(info, device)) },
    SEPARATOR,
    c.isEffect && { label: c.vertical ? "Move up" : "Move left", disabled: c.index <= 0, run: () => d.run({ type: "move_effect", device: device.id, index: c.index - 1 }) },
    c.isEffect && {
      label: c.vertical ? "Move down" : "Move right",
      disabled: c.index >= c.count - 1,
      run: () => d.run({ type: "move_effect", device: device.id, index: c.index + 1 }),
    },
    SEPARATOR,
    { label: c.isEffect ? "Remove effect" : "Remove instrument", danger: true, run: () => d.run({ type: "remove_device", device: device.id }) },
  ]);
}
