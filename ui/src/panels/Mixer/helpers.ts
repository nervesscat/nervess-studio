// Pure helpers for the mixer: meter frames, solo/mute logic as commands.

import type { Command, Device, DeviceInfo, Id, MeterFrame, Project, StereoLevel, Track } from "../../api/types";

/** A frame older than this reads as silence (the stream stops when the transport does). */
export const STALE_MS = 300;

/** The level for `key` (a track id, or "master") from the latest frame, or null when stale. */
export function levelFrom(frame: MeterFrame | null, at: number, now: number, key: Id | "master"): StereoLevel | null {
  if (!frame || now - at > STALE_MS) return null;
  return key === "master" ? frame.master : frame.tracks[String(key)] ?? null;
}

/** Whether a track is heard: not muted, and soloed when anything is. */
export function isAudible(track: Track, anySolo: boolean): boolean {
  return !track.mute && (!anySolo || track.solo);
}

/**
 * Solo as commands. Plain click toggles this track's solo; exclusive (Ctrl/Alt click) solos
 * only this track, or clears every solo when it was already the only one.
 */
export function soloCommands(project: Project, track: Id, exclusive: boolean): Command[] {
  const t = project.tracks.find((x) => x.id === track);
  if (!t) return [];
  if (!exclusive) return [{ type: "set_track_solo", track, solo: !t.solo }];
  const onlyThis = t.solo && project.tracks.every((x) => x.id === track || !x.solo);
  return project.tracks
    .map((x) => ({ x, solo: onlyThis ? false : x.id === track }))
    .filter(({ x, solo }) => x.solo !== solo)
    .map(({ x, solo }) => ({ type: "set_track_solo", track: x.id, solo }));
}

/** Mute as commands; exclusive mutes every other track and unmutes this one. */
export function muteCommands(project: Project, track: Id, exclusive: boolean): Command[] {
  const t = project.tracks.find((x) => x.id === track);
  if (!t) return [];
  if (!exclusive) return [{ type: "set_track_mute", track, mute: !t.mute }];
  return project.tracks
    .map((x) => ({ x, mute: x.id !== track }))
    .filter(({ x, mute }) => x.mute !== mute)
    .map(({ x, mute }) => ({ type: "set_track_mute", track: x.id, mute }));
}

/** Where a dragged strip lands: the index `move_track` takes, or null for no move. */
export function dropIndex(order: readonly Id[], dragged: Id, target: Id, after: boolean): number | null {
  const from = order.indexOf(dragged);
  const to0 = order.indexOf(target);
  if (from < 0 || to0 < 0) return null;
  let to = to0 + (after ? 1 : 0);
  if (from < to) to--;
  return to === from ? null : to;
}

/** The peak to show over a meter: the louder channel, as dB text. */
export function peakText(peak: number): string {
  if (!(peak > 0)) return "-inf";
  const db = 20 * Math.log10(peak);
  return db <= -60 ? "-inf" : `${db > 0 ? "+" : ""}${db.toFixed(1)}`;
}

/** A slot's label: the device's own name, or its kind's name when it was left as the kind. */
export function slotName(d: Device, devices: readonly DeviceInfo[]): string {
  if (d.name && d.name !== d.kind) return d.name;
  return devices.find((i) => i.kind === d.kind)?.name ?? d.kind;
}

/** Send knobs run from silence (no send) to +6 dB; a new send starts at -12 dB when reset. */
export const SEND_MIN_DB = -60;
export const SEND_MAX_DB = 6;
export const SEND_DEFAULT_DB = -12;

/** A send knob's value as a command: at the bottom the send goes, anywhere else it is set. */
export function sendCommand(track: Id, target: Id, levelDb: number, preFader: boolean): Command {
  if (levelDb <= SEND_MIN_DB + 1e-6) return { type: "remove_send", track, target };
  return { type: "set_send", track, target, level_db: Math.min(SEND_MAX_DB, levelDb), pre_fader: preFader };
}

/** Tracks, then returns (the mixer shows returns after the tracks, before the master). */
export function splitReturns(tracks: readonly Track[]): { tracks: Track[]; returns: Track[] } {
  return { tracks: tracks.filter((t) => t.kind !== "return"), returns: tracks.filter((t) => t.kind === "return") };
}
