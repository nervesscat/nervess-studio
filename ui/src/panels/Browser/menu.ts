// The browser's right-click menu for a device or preset row: where to add it, or apply the
// preset to the device that is selected. Pure: the panel passes what to do.

import { SEPARATOR, tidyEntries, type MenuEntry } from "../../overlays/ContextMenu/menu";
import type { DeviceTarget } from "../../lib/devices";
import type { Row } from "./tree";

export interface BrowserMenuContext {
  /** The selected track, if any. */
  track: { id: number; name: string; kind: string; hasInstrument: boolean } | null;
  /** The selected device, if any (a preset of its kind applies in place). */
  device: { id: number; kind: string; name: string } | null;
}

export interface BrowserMenuActions {
  add: (target: DeviceTarget) => void;
  applyPreset: () => void;
  toggle: () => void;
}

export function browserRowMenu(r: Row, ctx: BrowserMenuContext, act: BrowserMenuActions): MenuEntry[] {
  if (r.type === "section" || r.type === "category") return [{ label: r.open ? "Collapse" : "Expand", run: act.toggle }];
  if (!r.info) return [];
  const { track, device } = ctx;
  const applies = r.type === "preset" && device?.kind === r.info.kind;
  const what = r.preset ? `${r.info.name} — ${r.preset}` : r.info.name;
  if (r.role === "instrument") {
    const onTrack = track && track.kind === "instrument";
    return tidyEntries([
      applies && { label: `Apply to ${device!.name}`, run: act.applyPreset },
      applies && SEPARATOR,
      { label: `Add ${what} on a new track`, run: () => act.add({ newTrack: true }) },
      onTrack && {
        label: track!.hasInstrument ? `Replace the instrument of ${track!.name}` : `Put on ${track!.name}`,
        run: () => act.add({ track: track!.id }),
      },
      r.type === "device" && r.info.presets?.length ? SEPARATOR : null,
      r.type === "device" && r.info.presets?.length ? { label: r.open ? "Hide presets" : showPresets(r.info.presets.length), run: act.toggle } : null,
    ]);
  }
  return tidyEntries([
    applies && { label: `Apply to ${device!.name}`, run: act.applyPreset },
    applies && SEPARATOR,
    track && { label: `Add ${what} to ${track.name}`, run: () => act.add({ track: track.id }) },
    { label: `Add ${what} to Master`, run: () => act.add({ master: true }) },
    r.type === "device" && r.info.presets?.length ? SEPARATOR : null,
    r.type === "device" && r.info.presets?.length ? { label: r.open ? "Hide presets" : showPresets(r.info.presets.length), run: act.toggle } : null,
  ]);
}

const showPresets = (n: number) => `Show ${n} preset${n === 1 ? "" : "s"}`;
