// Devices a song holds that this studio cannot load: a plugin that is not installed here, or a
// device of a newer version. They keep their settings in the song, and make or change no sound.

import type { Device, Id, Project } from "../api/types";

type Kinds = readonly { kind: string }[];

/** Whether `d` cannot be loaded. Never before the studio has listed its devices. */
export const isMissing = (d: Pick<Device, "kind">, devices: Kinds): boolean => devices.length > 0 && !devices.some((i) => i.kind === d.kind);

/** What is missing, for a label's tooltip and the rack. */
export const missingWord = (kind: string) => (/^(synth|fx)\./.test(kind) ? "Not in this version of the studio" : "Plugin not installed");

/** What that does to the sound. */
export const missingEffect = (instrument: boolean) => (instrument ? "The track is silent without it." : "The sound passes through unchanged.");

/** The song's devices that cannot be loaded, with their track (null: the master). */
export function missingDevices(project: Project, devices: Kinds): { device: Device; track: Id | null }[] {
  const all = project.tracks.flatMap((t) => [...(t.instrument ? [t.instrument] : []), ...t.bus.effects].map((device) => ({ device, track: t.id as Id | null })));
  return [...all, ...project.master.effects.map((device) => ({ device, track: null }))].filter((m) => isMissing(m.device, devices));
}

/** "Not installed: SuperLead, Big Verb." with each name once. */
export function missingNotice(missing: readonly { device: Device }[]): string {
  const names = [...new Set(missing.map((m) => m.device.name || m.device.kind))];
  const shown = names.slice(0, 3).join(", ") + (names.length > 3 ? ` and ${names.length - 3} more` : "");
  return `This song uses ${names.length === 1 ? "a plugin that is" : "plugins that are"} not installed here: ${shown}.`;
}
