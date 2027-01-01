// What the sample browser's menus do: load a folder as a drum kit, load a sample into the
// selected sampler or drum pad. Each load is undoable (set_device_data).

import { api } from "../../api/client";
import type { BrowserEntry, BrowserPlace, Device, Project } from "../../api/types";
import { addDevice } from "../../lib/devices";
import { useStudio } from "../../store";

/** Instruments that load a folder of hits as their `kit` (studio-library `KIT_KINDS`). */
export const KIT_KINDS = ["synth.drumsampler", "synth.drummachine"];

/** A folder of a place as an absolute path (`rel` is `/`-separated). */
export function folderPath(place: Pick<BrowserPlace, "path">, rel: string): string {
  const sep = place.path.includes("\\") && !place.path.includes("/") ? "\\" : "/";
  const base = place.path.replace(/[\\/]+$/, "");
  return rel ? `${base}${sep}${rel.split("/").join(sep)}` : base;
}

/** The selected device, if it is a sample-based instrument. */
export function selectedSampler(project: Project | null, selectedDevice: number | null): Device | null {
  if (!project || selectedDevice === null) return null;
  for (const t of project.tracks) {
    const d = t.instrument;
    if (d && d.id === selectedDevice && (d.kind === "synth.sampler" || KIT_KINDS.includes(d.kind))) return d;
  }
  return null;
}

/** The drum sampler pad a name suggests (a short form of the kit-folder rules). */
export function padFor(name: string): number {
  const n = name.toLowerCase();
  const lead = /^(\d+)\s/.exec(n);
  if (lead && +lead[1] >= 1 && +lead[1] <= 16) return +lead[1];
  if (n.includes("open") && n.includes("hat")) return 11;
  if (n.includes("hat") || /\bhh\b/.test(n)) return 7;
  if (n.includes("kick") || /\bbd\b/.test(n)) return 1;
  if (n.includes("rim")) return 2;
  if (n.includes("snare")) return 3;
  if (n.includes("clap")) return 4;
  if (n.includes("tom")) return n.includes("low") ? 6 : n.includes("high") ? 13 : 10;
  if (n.includes("crash")) return 14;
  if (n.includes("ride")) return 16;
  return 5;
}

/** Loads a folder of hits onto the selected drum sampler, or a new drum sampler track. */
export async function loadKit(folder: string, name: string) {
  const st = useStudio.getState();
  const run = st.oneStep();
  const sel = selectedSampler(st.project, st.selectedDevice);
  const device = sel && KIT_KINDS.includes(sel.kind) ? sel.id : await addDevice({ kind: "synth.drumsampler", role: "instrument" }, { newTrack: true }, run);
  if (device === null) return;
  await run({ type: "set_device_data", device, key: "kit", value: folder });
  st.note("kit_load", { device, folder: name });
}

/** Loads a folder of note-named files (piano_C4.wav, ...) into the selected sampler as zones. */
export async function loadMultisample(folder: string, name: string) {
  const st = useStudio.getState();
  const run = st.oneStep();
  const sel = selectedSampler(st.project, st.selectedDevice);
  const device = sel?.kind === "synth.sampler" ? sel.id : await addDevice({ kind: "synth.sampler", role: "instrument" }, { newTrack: true }, run);
  if (device === null) return;
  await run({ type: "set_device_data", device, key: "folder", value: folder });
  st.note("multisample_load", { device, folder: name });
}

/** Loads a sample into the selected sampler (as its sample) or drum sampler (on its pad). */
export async function loadIntoSelected(e: BrowserEntry) {
  const st = useStudio.getState();
  const d = selectedSampler(st.project, st.selectedDevice);
  if (!d || e.kind !== "audio") return;
  try {
    const stored = await api.placeSample(e.path);
    const key = d.kind === "synth.sampler" ? "sample" : `pad.${padFor(e.name)}`;
    await st.run({ type: "set_device_data", device: d.id, key, value: stored.path });
    st.note("sample_load", { device: d.id, kind: d.kind, key, sample: e.name });
  } catch (err) {
    st.setError(`${e.name}: ${err instanceof Error ? err.message : err}`);
  }
}
