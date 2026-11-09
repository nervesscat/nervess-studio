// Pure helpers for the mixer: meter frames, solo/mute logic as commands.

import type { Command, Device, DeviceInfo, Id, MeterFrame, Project, StereoLevel, Track } from "../../api/types";
import { FADER_MAX_DB, MIN_DB, meterNorm, SILENT_DB } from "../../components/scale";
import { descendants } from "../Playlist/groups";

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
 * What a mute/solo click does: `single` toggles this track; `exclusive` (Ctrl/Cmd-click) makes
 * it the only one; `all` (Alt-click) sets every track to this track's new state.
 */
export type ClickMode = "single" | "exclusive" | "all";

/** The click mode a mouse event's modifiers ask for. */
export function clickMode(e: { altKey: boolean; ctrlKey: boolean; metaKey: boolean }): ClickMode {
  if (e.altKey) return "all";
  return e.ctrlKey || e.metaKey ? "exclusive" : "single";
}

const asMode = (m: ClickMode | boolean): ClickMode => (m === true ? "exclusive" : m === false ? "single" : m);

/** Every track set to `on`, as commands for the ones that change. */
function setAll<C extends Command>(project: Project, get: (t: Track) => boolean, on: boolean, make: (t: Id, on: boolean) => C): C[] {
  return project.tracks.filter((x) => get(x) !== on).map((x) => make(x.id, on));
}

/**
 * Solo as commands. Plain click toggles this track's solo; exclusive solos only this track,
 * or clears every solo when it was already the only one; all solos (or unsolos) every track.
 */
export function soloCommands(project: Project, track: Id, mode: ClickMode | boolean): Command[] {
  const t = project.tracks.find((x) => x.id === track);
  if (!t) return [];
  const m = asMode(mode);
  const set = (id: Id, solo: boolean): Command => ({ type: "set_track_solo", track: id, solo });
  if (m === "single") return [set(track, !t.solo)];
  if (m === "all") return setAll(project, (x) => x.solo, !t.solo, set);
  const onlyThis = t.solo && project.tracks.every((x) => x.id === track || !x.solo);
  return project.tracks
    .map((x) => ({ x, solo: onlyThis ? false : x.id === track }))
    .filter(({ x, solo }) => x.solo !== solo)
    .map(({ x, solo }) => set(x.id, solo));
}

/** Mute as commands; exclusive mutes every other track and unmutes this one; all mutes (or unmutes) every track. */
export function muteCommands(project: Project, track: Id, mode: ClickMode | boolean): Command[] {
  const t = project.tracks.find((x) => x.id === track);
  if (!t) return [];
  const m = asMode(mode);
  const set = (id: Id, mute: boolean): Command => ({ type: "set_track_mute", track: id, mute });
  if (m === "single") return [set(track, !t.mute)];
  if (m === "all") return setAll(project, (x) => x.mute, !t.mute, set);
  return project.tracks
    .map((x) => ({ x, mute: x.id !== track }))
    .filter(({ x, mute }) => x.mute !== mute)
    .map(({ x, mute }) => set(x.id, mute));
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

/** Where a channel can send: every return, then every group other than itself (feedback routes are refused by the studio). */
export function sendTargets(tracks: readonly Track[], self: Id): { id: Id; name: string }[] {
  const returns = tracks.filter((t) => t.kind === "return");
  const groups = tracks.filter((t) => t.kind === "group" && t.id !== self);
  return [...returns, ...groups].map((t) => ({ id: t.id, name: t.name }));
}

/** Tracks, then returns (the mixer shows returns after the tracks, before the master). */
export function splitReturns(tracks: readonly Track[]): { tracks: Track[]; returns: Track[] } {
  return { tracks: tracks.filter((t) => t.kind !== "return"), returns: tracks.filter((t) => t.kind === "return") };
}

/** The meter scale's labelled dB marks (the meter runs linear in dB over -60..+6). */
export const METER_TICKS = [6, 0, -6, -12, -24, -36, -48, -60] as const;
/** Mirrors the meter's layout: a clip light of this height and a 1 px gap above the bar. */
const METER_CLIP_H = 3;

/** Where each mark sits on a meter `height` px tall, top-down, as the meter itself draws it. */
export function meterTicks(height: number, ticks: readonly number[] = METER_TICKS): { db: number; y: number }[] {
  const top = METER_CLIP_H + 1;
  const bar = Math.max(0, height - top);
  return ticks.map((db) => ({ db, y: Math.round(top + (1 - meterNorm(db)) * bar) }));
}

/** A tick's label: "+6", "0", "-12". */
export const tickLabel = (db: number): string => (db > 0 ? `+${db}` : String(db));

/** Whether a level went over full scale (a clip on either channel). */
export function isClip(level: StereoLevel | null): boolean {
  return !!level && (level[0] > 1 || level[1] > 1);
}

/** Where the mixer keeps its narrow/wide strip choice. */
export const NARROW_KEY = "nervess.mixer.narrow";

type KeyValue = Pick<Storage, "getItem" | "setItem">;
const store = (): KeyValue | undefined => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
};

/** The saved narrow/wide choice; wide when nothing (or nothing readable) is stored. */
export function loadNarrow(s: KeyValue | undefined = store()): boolean {
  try {
    return s?.getItem(NARROW_KEY) === "1";
  } catch {
    return false;
  }
}

/** Saves the narrow/wide choice; a blocked or full storage is ignored. */
export function saveNarrow(narrow: boolean, s: KeyValue | undefined = store()): void {
  try {
    s?.setItem(NARROW_KEY, narrow ? "1" : "0");
  } catch {
    // Private window or blocked storage: the choice just is not remembered.
  }
}

/** The chain an effect sits in: its track's id, or null for the master; undefined when not found. */
export function effectOwner(project: Project, device: Id): { track: Id | null; index: number; effect: Device } | undefined {
  for (const t of project.tracks) {
    const i = t.bus.effects.findIndex((d) => d.id === device);
    if (i >= 0) return { track: t.id, index: i, effect: t.bus.effects[i] };
  }
  const i = project.master.effects.findIndex((d) => d.id === device);
  return i >= 0 ? { track: null, index: i, effect: project.master.effects[i] } : undefined;
}

/**
 * What dropping an effect slot does: `index` is the gap it lands in on `track`'s chain (null for
 * the master). A move reorders within its chain or moves to another one; a copy (Alt held) adds
 * the same kind there and gives it the original's params, data, bypass and sidechain, all in one
 * batch (one undo step). The copy's id is the project's next one, which `add_effect` takes.
 */
export function insertDropCommands(project: Project, device: Id, track: Id | null, index: number, copy: boolean): Command[] {
  const src = effectOwner(project, device);
  if (!src) return [];
  if (track !== null && !project.tracks.some((t) => t.id === track)) return [];
  const d = src.effect;
  if (!copy) {
    if (src.track !== track) return [{ type: "move_effect_to_track", device, track, index }];
    const to = src.index < index ? index - 1 : index;
    return to === src.index ? [] : [{ type: "move_effect", device, index: to }];
  }
  const id = project.next_id;
  const out: Command[] = [{ type: "add_effect", track, kind: d.kind, name: d.name, index }];
  if (Object.keys(d.params).length > 0) out.push({ type: "set_params", device: id, params: { ...d.params } });
  for (const [key, value] of Object.entries(d.data ?? {})) out.push({ type: "set_device_data", device: id, key, value });
  if (d.bypass) out.push({ type: "set_bypass", device: id, bypass: true });
  if (d.sidechain != null && d.sidechain !== track) out.push({ type: "set_sidechain", device: id, source: d.sidechain });
  return out;
}

/** A track's share of the audio deadline from the latest meter frame; 0 when stale or absent. */
export function dspShare(frame: MeterFrame | null, at: number, now: number, track: Id): number {
  if (!frame?.dsp || now - at > STALE_MS) return 0;
  const v = frame.dsp[String(track)];
  return typeof v === "number" && Number.isFinite(v) && v > 0 ? v : 0;
}

/** "12%", "<1%", or "" (nothing to show). */
export function dspText(share: number): string {
  if (!(share > 0)) return "";
  if (share < 0.01) return "<1%";
  return `${Math.min(999, Math.round(share * 100))}%`;
}

/** How much of the deadline: "low" under 10%, "mid" under 25%, "high" above. */
export function dspBand(share: number): "low" | "mid" | "high" {
  return share < 0.1 ? "low" : share < 0.25 ? "mid" : "high";
}

/**
 * The strip's monitor switch: hidden unless the track is an armed audio track and the studio
 * has live input; disabled without an audio input; else on or off as the studio monitors.
 */
export function monitorState(
  track: Pick<Track, "kind" | "armed">,
  io: { audio_input: unknown; monitoring: boolean } | null,
): "hidden" | "no-input" | "on" | "off" {
  if (track.kind !== "audio" || !track.armed || !io) return "hidden";
  if (!io.audio_input) return "no-input";
  return io.monitoring ? "on" : "off";
}

/**
 * Where a track's output can go: the master (not listed, it is always there) or a group track
 * that is neither the track itself nor inside it (a group never feeds its own descendants, so
 * routing cannot loop). Returns always go to the master: they get no targets.
 */
export function outputTargets(tracks: readonly Track[], track: Id): Track[] {
  const t = tracks.find((x) => x.id === track);
  if (!t || t.kind === "return") return [];
  const inside = new Set(t.kind === "group" ? descendants(tracks, track) : []);
  return tracks.filter((g) => g.kind === "group" && g.id !== track && !inside.has(g.id));
}

/** The group a track's output goes to, or null for the master (also when its group is gone). */
export function outputOf(tracks: readonly Track[], track: Id): Id | null {
  const g = tracks.find((x) => x.id === track)?.group;
  return g != null && outputTargets(tracks, track).some((x) => x.id === g) ? g : null;
}

/** Routes a track to a group (or the master, null); null when that is not allowed or no change. */
export function outputCommand(tracks: readonly Track[], track: Id, group: Id | null): Command | null {
  const t = tracks.find((x) => x.id === track);
  if (!t || (t.group ?? null) === group) return null;
  if (group !== null && !outputTargets(tracks, track).some((x) => x.id === group)) return null;
  if (group === null && t.kind === "return") return null;
  return { type: "set_track_group", track, group };
}

/** A fader nudge by `by` dB from `db`: within the fader's range, to 0.1 dB; null when it stays put. */
export function nudgeDb(db: number, by: number): number | null {
  // From silence (or below the scale) a nudge up starts at the bottom of the scale.
  const from = !Number.isFinite(db) || db <= MIN_DB ? (by > 0 ? MIN_DB : SILENT_DB) : db;
  let next = Math.round((from + by) * 10) / 10;
  if (next > FADER_MAX_DB) next = FADER_MAX_DB;
  if (next <= MIN_DB) next = SILENT_DB;
  return next === db ? null : next;
}

/** The selected track's fader nudged by `by` dB, as one command (one undo step per press). */
export function volumeNudgeCommand(project: Project, track: Id, by: number): Command | null {
  const t = project.tracks.find((x) => x.id === track);
  const next = t ? nudgeDb(t.bus.volume_db, by) : null;
  return next === null ? null : { type: "set_track_volume", track, volume_db: next };
}

/** The track's fader back to unity (0 dB); null when it is there already. */
export function unityCommand(project: Project, track: Id): Command | null {
  const t = project.tracks.find((x) => x.id === track);
  return !t || t.bus.volume_db === 0 ? null : { type: "set_track_volume", track, volume_db: 0 };
}

/** Arm toggled on the track; returns have no arm. */
export function armToggleCommand(project: Project, track: Id): Command | null {
  const t = project.tracks.find((x) => x.id === track);
  return !t || t.kind === "return" ? null : { type: "set_track_armed", track, armed: !t.armed };
}

/** Every solo (or mute) cleared, as commands for the tracks that have one. */
export function clearCommands(project: Project, what: "solo" | "mute"): Command[] {
  return what === "solo"
    ? setAll(project, (x) => x.solo, false, (track, solo) => ({ type: "set_track_solo", track, solo }))
    : setAll(project, (x) => x.mute, false, (track, mute) => ({ type: "set_track_mute", track, mute }));
}
