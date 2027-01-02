// Adding a device from the browser (double-click, Enter or drag and drop), shared by every
// panel that accepts a drop (playlist, mixer, rack).

import type { Command, DeviceInfo, Id, TrackKind } from "../api/types";
import { useStudio } from "../store";

/** Drag type of a new device dragged from the browser (moving an existing one uses another). */
export const NEW_DEVICE_TYPE = "application/x-nervess-new-device";

export interface DevicePayload {
  kind: string;
  role: DeviceInfo["role"];
  /** A preset to apply once it is added. */
  preset?: string;
}

export function setDevicePayload(dt: DataTransfer, p: DevicePayload) {
  dt.setData(NEW_DEVICE_TYPE, JSON.stringify(p));
  dt.setData("text/plain", p.preset ? `${p.kind} (${p.preset})` : p.kind);
  dt.effectAllowed = "copy";
}

/** True while a browser device is dragged over (types are readable during dragover; data is not). */
export const isDeviceDrag = (dt: DataTransfer) => dt.types.includes(NEW_DEVICE_TYPE);

export function readDevicePayload(dt: DataTransfer): DevicePayload | null {
  try {
    const p = JSON.parse(dt.getData(NEW_DEVICE_TYPE));
    return typeof p?.kind === "string" && (p.role === "instrument" || p.role === "effect") ? p : null;
  } catch {
    return null;
  }
}

/** Where a device goes: a track, the master bus (effects), or a new track (instruments). */
export type DeviceTarget = { track: Id } | { master: true } | { newTrack: true };

/** The preset's values for every param (defaults for the rest), or null for none. */
export function presetParams(info: DeviceInfo | undefined, preset: string | undefined): Record<string, number> | null {
  if (!info || !preset) return null;
  const pr = (info as DeviceInfo & { presets?: { name: string; params: [string, number][] | Record<string, number> }[] })
    .presets?.find((p) => p.name === preset);
  if (!pr) return null;
  const values: Record<string, number> = Array.isArray(pr.params) ? Object.fromEntries(pr.params) : pr.params;
  const out: Record<string, number> = {};
  for (const p of info.params) out[p.id] = values[p.id] ?? p.default;
  return out;
}

/**
 * The first command for adding `p` at `target`; null when it cannot go there (an instrument on
 * an audio track or the master). An instrument on a new track starts with `add_track`.
 */
export function firstCommand(p: DevicePayload, target: DeviceTarget, trackKind?: TrackKind): Command | null {
  if (p.role === "effect") {
    if ("master" in target) return { type: "add_effect", track: null, kind: p.kind, name: null, index: null };
    if ("track" in target) return { type: "add_effect", track: target.track, kind: p.kind, name: null, index: null };
    return null;
  }
  if ("track" in target) {
    return trackKind && trackKind !== "instrument" ? null : { type: "set_instrument", track: target.track, kind: p.kind, name: null };
  }
  if ("newTrack" in target) return { type: "add_track", name: "", kind: "instrument", color: null, index: null };
  return null;
}

/**
 * Adds a device: runs the commands (a new track and its instrument, then the preset) and selects
 * the result. Returns the new device's id. It is one undo step, and so is what the caller adds to it
 * with the same `run`.
 */
export async function addDevice(p: DevicePayload, target: DeviceTarget, run = useStudio.getState().oneStep()): Promise<Id | null> {
  const st = useStudio.getState();
  const project = st.project;
  if (!project) return null;
  const info = st.devices.find((d) => d.kind === p.kind);
  const track = "track" in target ? project.tracks.find((t) => t.id === target.track) : undefined;
  let cmd = firstCommand(p, target, track?.kind);
  if (!cmd) {
    st.setError(p.role === "instrument" ? "Instruments go on instrument tracks" : "Effects go on a track or the master");
    return null;
  }
  let trackId: Id | null = track?.id ?? null;
  if (cmd.type === "add_track") {
    cmd = { ...cmd, name: p.preset ?? info?.name ?? p.kind };
    const created = await run(cmd);
    trackId = created[0]?.[0] ?? null;
    if (trackId === null) return null;
    cmd = { type: "set_instrument", track: trackId, kind: p.kind, name: null };
  }
  const device = (await run(cmd))[0]?.[0] ?? null;
  if (device === null) return null;
  const params = presetParams(info, p.preset);
  if (params) {
    await run({ type: "set_params", device, params });
    st.note("preset_load", { device, kind: p.kind, preset: p.preset });
  }
  st.select({ selectedDevice: device, ...(trackId !== null ? { selectedTrack: trackId } : {}) });
  return device;
}

/** Where Enter / double-click puts a device; `replace` puts an instrument on the selected track. */
export function defaultTarget(role: DeviceInfo["role"], replace = false): DeviceTarget {
  const { project, selectedTrack } = useStudio.getState();
  const track = project?.tracks.find((t) => t.id === selectedTrack);
  if (role === "effect") return track ? { track: track.id } : { master: true };
  if (track && track.kind === "instrument" && (replace || !track.instrument)) return { track: track.id };
  return { newTrack: true };
}
