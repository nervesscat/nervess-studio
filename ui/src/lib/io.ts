// Live input helpers shared by the transport bar, the Input panel and MIDI learn. Pure, except
// `startLearn`, which asks the studio.

import { api } from "../api/client";
import type { DeviceInfo, Id, MappingTarget, MidiMapping, Project } from "../api/types";
import { useStudio } from "../store";
import { paramName } from "./paramName";

/** Whether two mapping targets drive the same control. */
export function sameTarget(a: MappingTarget | null | undefined, b: MappingTarget | null | undefined): boolean {
  if (!a || !b || a.type !== b.type) return false;
  const x = a as Record<string, unknown>;
  const y = b as Record<string, unknown>;
  return x.device === y.device && x.param === y.param && x.track === y.track;
}

/** The mapping that drives `target`, if any. */
export function mappingFor(mappings: readonly MidiMapping[] | undefined, target: MappingTarget): MidiMapping | undefined {
  return mappings?.find((m) => sameTarget(m.target, target));
}

function findDevice(p: Project | null, id: Id) {
  if (!p) return undefined;
  for (const t of p.tracks) {
    if (t.instrument?.id === id) return { device: t.instrument, track: t };
    const fx = t.bus.effects.find((d) => d.id === id);
    if (fx) return { device: fx, track: t };
  }
  const m = p.master.effects.find((d) => d.id === id);
  return m ? { device: m, track: null } : undefined;
}

/** The parameters of a device of the open song, as the studio describes its kind. */
export function deviceParams(id: Id) {
  const { project, devices } = useStudio.getState();
  const kind = findDevice(project, id)?.device.kind;
  return devices.find((d) => d.kind === kind)?.params ?? [];
}

/** What a mapping drives, readably: "Lead · Poly · Cutoff", "Bass volume", "Master volume". */
export function describeTarget(t: MappingTarget, project: Project | null, devices: readonly DeviceInfo[]): string {
  const trackName = (id: Id) => project?.tracks.find((x) => x.id === id)?.name ?? `track #${id}`;
  switch (t.type) {
    case "param":
    case "bypass": {
      const found = findDevice(project, t.device);
      const where = found ? `${found.track ? found.track.name : "Master"} · ${found.device.name}` : `device #${t.device}`;
      if (t.type === "bypass") return `${where} · on/off`;
      const info = found && devices.find((d) => d.kind === found.device.kind);
      const param = info?.params.find((p) => p.id === t.param);
      return `${where} · ${info && param ? paramName(param, info.params) : t.param}`;
    }
    case "track_volume":
      return `${trackName(t.track)} volume`;
    case "track_pan":
      return `${trackName(t.track)} pan`;
    case "track_mute":
      return `${trackName(t.track)} mute`;
    case "track_solo":
      return `${trackName(t.track)} solo`;
    case "track_armed":
      return `${trackName(t.track)} arm`;
    case "master_volume":
      return "Master volume";
    case "tempo":
      return "Tempo";
  }
}

/** "CC 74 · ch 1", or "CC 74 · any ch" (channels shown 1-based, as on hardware). */
export function describeCc(m: Pick<MidiMapping, "cc" | "channel">): string {
  return `CC ${m.cc} · ${m.channel === null ? "any ch" : `ch ${m.channel + 1}`}`;
}

/**
 * Where a live note goes: nowhere in particular (the studio plays the armed instrument tracks)
 * when one is armed, else the selected instrument track.
 */
export function liveNoteTrack(project: Project | null, selectedTrack: Id | null): Id | undefined {
  if (!project) return undefined;
  if (project.tracks.some((t) => t.armed && t.kind === "instrument")) return undefined;
  const sel = project.tracks.find((t) => t.id === selectedTrack);
  return sel?.kind === "instrument" ? sel.id : undefined;
}

/** Quantise-on-record grids, in beats (0 = off). */
export const QUANTIZE_GRIDS: readonly { grid: number; label: string }[] = [
  { grid: 0, label: "Q off" },
  { grid: 1, label: "1/4" },
  { grid: 0.5, label: "1/8" },
  { grid: 0.25, label: "1/16" },
  { grid: 0.125, label: "1/32" },
  { grid: 2 / 3, label: "1/4T" },
  { grid: 1 / 3, label: "1/8T" },
  { grid: 1 / 6, label: "1/16T" },
];

/** The grid option closest to `grid` (the server may send 0.333…). */
export function quantizeIndex(grid: number | null | undefined): number {
  if (!grid) return 0;
  let best = 1;
  for (let i = 1; i < QUANTIZE_GRIDS.length; i++) {
    if (Math.abs(QUANTIZE_GRIDS[i].grid - grid) < Math.abs(QUANTIZE_GRIDS[best].grid - grid)) best = i;
  }
  return best;
}

/** Arms MIDI learn for a control: the next CC moved on a controller is mapped to it. */
export function startLearn(target: MappingTarget) {
  const s = useStudio.getState();
  if (!s.ioAvailable) {
    s.setError("MIDI learn needs a studio with live input");
    return;
  }
  const learning = sameTarget(s.io?.learn, target);
  void s.ioCall(() => (learning ? api.io.cancelLearn() : api.io.learn(target)));
}

/** Removes a mapping (an undoable `remove_midi_mapping`). */
export function removeMapping(mapping: Id) {
  void useStudio.getState().run({ type: "remove_midi_mapping", mapping });
}
