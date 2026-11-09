// More of what the command palette offers, built from the project and the device list: new
// tracks of every kind, a device straight with one of its presets, and the selected device's
// presets. Pure: each entry says what to do (`act`), and the palette runs it.

import type { AdjectiveId, AdjectiveTarget, Device, DeviceInfoWithPresets, Id, Project, TrackKind } from "../api/types";
import { presetsOf, presetValues, setParamsCommand } from "../panels/DeviceRack/helpers";
import type { Command } from "../api/types";

export type PaletteAct =
  | { do: "run"; commands: Command[]; selectCreated?: "track"; taste?: { what: string; detail: Record<string, unknown> } }
  | { do: "addDevice"; kind: string; role: "instrument" | "effect"; preset?: string }
  | { do: "adjective"; target: AdjectiveTarget; adjective: AdjectiveId; amount: number }
  | { do: "open"; url: string };

export interface PaletteEntry {
  id: string;
  label: string;
  group: string;
  act: PaletteAct;
}

const TRACK_KINDS: { kind: TrackKind; label: string }[] = [
  { kind: "instrument", label: "Instrument" },
  { kind: "audio", label: "Audio" },
  { kind: "return", label: "Return bus" },
  { kind: "group", label: "Group" },
];

/** "Add track: Instrument / Audio / Return bus / Group", appended after the selected track. */
export function trackEntries(project: Pick<Project, "tracks"> | null, selectedTrack: Id | null): PaletteEntry[] {
  const at = project ? project.tracks.findIndex((t) => t.id === selectedTrack) : -1;
  const index = at >= 0 ? at + 1 : null;
  return TRACK_KINDS.map(({ kind, label }) => ({
    id: `addtrk:${kind}`,
    label: `Add track: ${label}`,
    group: "Tracks",
    act: { do: "run", commands: [{ type: "add_track", name: "", kind, color: null, index }], selectCreated: "track" },
  }));
}

/** "Add instrument: Poly — Warm Pad": a device and its preset in one go, for every preset. */
export function devicePresetEntries(devices: readonly DeviceInfoWithPresets[]): PaletteEntry[] {
  const out: PaletteEntry[] = [];
  for (const d of devices) {
    const role = d.role === "instrument" ? "instrument" : "effect";
    for (const p of presetsOf(d)) {
      out.push({
        id: `devpre:${d.kind}:${p.name}`,
        label: `Add ${role}: ${d.name} — ${p.name}`,
        group: "Presets",
        act: { do: "addDevice", kind: d.kind, role, preset: p.name },
      });
    }
  }
  return out;
}

/** Every device in the project by id. */
export function findDevice(project: Pick<Project, "tracks" | "master"> | null, id: Id | null): Device | null {
  if (!project || id === null) return null;
  for (const bus of [project.master, ...project.tracks.map((t) => t.bus)]) {
    const d = bus?.effects?.find((e) => e.id === id);
    if (d) return d;
  }
  return project.tracks.find((t) => t.instrument?.id === id)?.instrument ?? null;
}

/** "Preset (Poly 1): Warm Pad" for the selected device: one SetParams, logged as a preset load. */
export function selectedPresetEntries(
  project: Pick<Project, "tracks" | "master"> | null,
  devices: readonly DeviceInfoWithPresets[],
  selectedDevice: Id | null,
): PaletteEntry[] {
  const device = findDevice(project, selectedDevice);
  const info = device && devices.find((d) => d.kind === device.kind);
  if (!device || !info) return [];
  const out: PaletteEntry[] = [];
  for (const p of presetsOf(info)) {
    const cmd = setParamsCommand(device, info, presetValues(info, p));
    if (!cmd) continue; // already there
    out.push({
      id: `pre:${device.id}:${p.name}`,
      label: `Preset (${device.name || info.name}): ${p.name}`,
      group: "Selected device",
      act: { do: "run", commands: [cmd], taste: { what: "preset_load", detail: { device: device.id, kind: device.kind, preset: p.name } } },
    });
  }
  return out;
}
