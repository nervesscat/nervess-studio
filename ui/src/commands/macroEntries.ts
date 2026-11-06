// Command palette entries for the sound macros: "Brighter (Poly 1)", "Track Bass: more space",
// on the selected device and the selected track. Pure, like the other palette entries.

import type { Id, Project } from "../api/types";
import { MACROS } from "../panels/DeviceRack/macros";
import { findDevice, type PaletteEntry } from "./paletteEntries";

const LABELS: Record<string, string> = {
  brighter: "Brighter",
  darker: "Darker",
  warmer: "Warmer",
  punchier: "Punchier",
  wider: "Wider",
  more_space: "More space",
  dirtier: "Dirtier",
  softer: "Softer",
};

export function macroEntries(
  project: Pick<Project, "tracks" | "master"> | null,
  selectedDevice: Id | null,
  selectedTrack: Id | null,
): PaletteEntry[] {
  const out: PaletteEntry[] = [];
  const device = findDevice(project, selectedDevice);
  if (device) {
    for (const m of MACROS) {
      out.push({
        id: `macro:dev:${device.id}:${m.id}`,
        label: `${LABELS[m.id]} (${device.name || device.kind})`,
        group: "Sound macros",
        act: { do: "adjective", target: { device: device.id }, adjective: m.id, amount: 1 },
      });
    }
  }
  const track = project?.tracks.find((t) => t.id === selectedTrack);
  if (track) {
    for (const m of MACROS) {
      out.push({
        id: `macro:trk:${track.id}:${m.id}`,
        label: `Track ${track.name}: ${LABELS[m.id].toLowerCase()}`,
        group: "Sound macros",
        act: { do: "adjective", target: { track: track.id }, adjective: m.id, amount: 1 },
      });
    }
  }
  return out;
}
