// Pure helpers for the console features: fader link groups, solo safe, VCAs, scenes, pan law.

import type { Command, Id, MixerScene, PanLaw, Project, Track } from "../../api/types";
import { FADER_MAX_DB, SILENT_DB } from "../../components/scale";
import { muteCommands, soloCommands, type ClickMode } from "./helpers";

/** A link group's letter: 0 → "A". */
export const linkLetter = (link: number): string => String.fromCharCode(65 + link);

/** The tracks moving with `track`: its link group's members (itself first), or just itself. */
export function linkedTracks(project: Project, track: Id): Track[] {
  const t = project.tracks.find((x) => x.id === track);
  if (!t) return [];
  if (t.link == null) return [t];
  return [t, ...project.tracks.filter((x) => x.id !== track && x.link === t.link)];
}

/**
 * A fader move on a linked track: every member moves by the same number of dB (one batch, one
 * undo step), each clamped to the fader's range. A silent member stays silent until the move
 * brings the others up, so the group keeps its balance.
 */
export function linkedVolumeCommands(project: Project, track: Id, volumeDb: number): Command[] {
  const members = linkedTracks(project, track);
  if (!members.length) return [];
  const delta = volumeDb - members[0].bus.volume_db;
  return members.map((m, i) => ({
    type: "set_track_volume",
    track: m.id,
    volume_db: i === 0 ? volumeDb : Math.max(SILENT_DB, Math.min(FADER_MAX_DB, m.bus.volume_db + delta)),
  }));
}

/** Mute with link groups: a plain click on a linked track sets the whole group to its new state. */
export function linkedMuteCommands(project: Project, track: Id, mode: ClickMode): Command[] {
  const members = linkedTracks(project, track);
  if (mode !== "single" || members.length < 2) return muteCommands(project, track, mode);
  const on = !members[0].mute;
  return members.filter((m) => m.mute !== on).map((m) => ({ type: "set_track_mute", track: m.id, mute: on }));
}

/** Solo with link groups, as mute. */
export function linkedSoloCommands(project: Project, track: Id, mode: ClickMode): Command[] {
  const members = linkedTracks(project, track);
  if (mode !== "single" || members.length < 2) return soloCommands(project, track, mode);
  const on = !members[0].solo;
  return members.filter((m) => m.solo !== on).map((m) => ({ type: "set_track_solo", track: m.id, solo: on }));
}

/** Clears every solo (solo-safe flags stay). */
export function clearSoloCommands(project: Project): Command[] {
  return project.tracks.filter((t) => t.solo).map((t) => ({ type: "set_track_solo", track: t.id, solo: false }));
}

/** The VCA a track is on, if it still exists. */
export function trackVca(project: Project, track: Track) {
  return track.vca == null ? undefined : project.vcas?.find((v) => v.id === track.vca);
}

/** The tracks assigned to a VCA. */
export function vcaMembers(project: Project, vca: Id): Track[] {
  return project.tracks.filter((t) => t.vca === vca);
}

/** A new VCA for the given tracks (none: an empty one to assign later). */
export function addVcaCommand(tracks: readonly Id[]): Command {
  return { type: "add_vca", name: null, tracks: [...tracks] };
}

/** The strips a scene would change if recalled now (tracks that exist and differ). */
export function sceneChanges(project: Project, scene: MixerScene): number {
  let n = 0;
  for (const s of scene.strips) {
    const t = project.tracks.find((x) => x.id === s.track);
    if (!t) continue;
    const b = t.bus;
    const sendsNow = JSON.stringify((t.sends ?? []).map((x) => [x.target, x.level_db, x.pre_fader]));
    const sendsThen = JSON.stringify((s.sends ?? []).map((x) => [x.target, x.level_db, x.pre_fader]));
    const differs =
      b.volume_db !== s.volume_db ||
      b.pan !== s.pan ||
      t.mute !== s.mute ||
      t.solo !== s.solo ||
      (b.trim_db ?? 0) !== s.trim_db ||
      !!b.phase_invert !== s.phase_invert ||
      (b.width ?? 1) !== s.width ||
      (t.kind !== "return" && sendsNow !== sendsThen);
    if (differs) n++;
  }
  return n + (project.master.volume_db !== scene.master_db ? 1 : 0);
}

/** The pan laws, as the header's choice offers them. */
export const PAN_LAWS: readonly { value: PanLaw; label: string; title: string }[] = [
  { value: "compensated", label: "0 dB (comp.)", title: "Constant power, centre at unity (hard sides +3 dB)" },
  { value: "minus3", label: "-3 dB", title: "Constant power: the centre is 3 dB down" },
  { value: "minus4_5", label: "-4.5 dB", title: "Between constant power and linear" },
  { value: "minus6", label: "-6 dB", title: "Linear: a centred mono signal sums to unity in mono" },
  { value: "balance", label: "Balance", title: "A balance control: centre at unity on both sides" },
];

/** Width as a percentage readout. */
export const formatWidth = (w: number): string => `${Math.round(w * 100)}%`;

/** Typed width: "120", "120%" or "1.2". */
export function parseWidth(text: string): number | null {
  const t = text.trim().replace("%", "");
  const v = Number(t);
  if (!t || !Number.isFinite(v)) return null;
  const w = text.includes("%") || v > 2 ? v / 100 : v;
  return Math.max(0, Math.min(2, w));
}

/** The VCA that is spilled, if it is there and holds a track: an empty one would leave an empty mixer. */
export function spilledVca(project: Project, vca: Id | null): Id | null {
  return vca !== null && project.vcas?.some((v) => v.id === vca) && vcaMembers(project, vca).length ? vca : null;
}

/** The tracks the mixer shows: all, or while a VCA is spilled its tracks, the groups they sit in and the returns. */
export function spillTracks(tracks: readonly Track[], vca: Id | null): Track[] {
  if (vca === null) return [...tracks];
  const keep = new Set<Id>();
  const byId = new Map(tracks.map((t) => [t.id, t]));
  for (const t of tracks) {
    if (t.vca !== vca) continue;
    keep.add(t.id);
    for (let g = t.group; g != null && !keep.has(g); g = byId.get(g)?.group) keep.add(g);
  }
  return tracks.filter((t) => keep.has(t.id) || t.kind === "return");
}
