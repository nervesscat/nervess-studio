// Which track holds a device, and how the selection follows a device or a track.

import type { Id, Project } from "../api/types";

/** The track holding `device` (`null` = master), or `undefined` when no chain has it. */
export function ownerOf(project: Project, device: Id): Id | null | undefined {
  if (project.master.effects.some((d) => d.id === device)) return null;
  for (const t of project.tracks) {
    if (t.instrument?.id === device || t.bus.effects.some((d) => d.id === device)) return t.id;
  }
  return undefined;
}

/** What the rack should do about a selected device. */
export interface DeviceFollow {
  /** The device now handled (the last one when this run follows nothing). */
  followed: Id | null;
  /** Bring the master chain into the rack. */
  master?: boolean;
  /** Select this track, so the device's chain shows. */
  track?: Id;
}

/**
 * The rack follows a selected device once: `followed` is the last device it handled. A device
 * selected elsewhere (the mixer's inserts) brings its owner track (or the master) into view;
 * a later project update must not pull the rack back to the track the device came from. A
 * device this project does not hold yet is not followed, so it is followed when it arrives.
 */
export function followDevice(project: Project, device: Id | null, selectedTrack: Id | null, followed: Id | null): DeviceFollow {
  if (device === null) return { followed: null };
  if (device === followed) return { followed };
  const owner = ownerOf(project, device);
  if (owner === undefined) return { followed };
  if (owner === null) return { followed: device, master: true };
  return { followed: device, master: false, ...(owner !== selectedTrack ? { track: owner } : {}) };
}

/**
 * The device selection after the selected track became `track`: a device of another track (or
 * of the master, when a track is selected) is dropped, so a stale device cannot take an edit
 * meant for the track now shown. A device this project does not hold stays: a tool selects the
 * device it has just made.
 */
export function deviceForTrack(project: Project, device: Id | null, track: Id | null): Id | null {
  if (device === null) return null;
  const owner = ownerOf(project, device);
  if (owner === undefined || owner === track) return device;
  return null;
}
