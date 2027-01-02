// Readable action-log lines: every command (and undo, redo, taste event) in words, with names
// from the current project and parameter names and units from the device descriptions.

import { barAt, barLength, meterAt, meterRuns } from "../../lib/meter";
import { plainError } from "../../lib/errors";
import { sigBeat } from "../../lib/time";
import { PAN_LAWS } from "../Mixer/console";
import type { ActionEntry, Command, Device, DeviceInfo, Id, Project } from "../../api/types";
import { formatDb, formatPan, formatValue } from "../../components/scale";
import { haystack, matchesQuery } from "./search";
import { soundName } from "../../lib/soundName";
import { sameStep } from "../../overlays/UndoHistory/history";
import { elsewhere, thingAt, type Names } from "./names";
import { paramName } from "../../lib/paramName";

export interface Context {
  project: Project | null;
  devices: readonly DeviceInfo[];
  /** The names the log gives to what is gone from the project (`namesIn`). */
  names?: Names;
  /** The entry being described: names are as of then. */
  seq?: number;
}

/** What a log line points at; clicking it selects these. */
export interface Target {
  track?: Id;
  clip?: Id;
  device?: Id;
}

const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
export const pitchName = (p: number): string => `${NOTE_NAMES[((p % 12) + 12) % 12]}${Math.floor(p / 12) - 1}`;

const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);
const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);
const quote = (s: string) => `“${s}”`;
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const trimNum = (n: number) => String(Math.round(n * 1000) / 1000);
const basename = (p: string) => p.split(/[\\/]/).pop() || p;

/** "set_track_volume" → "Set track volume". */
export const humanise = (s: string): string => {
  const t = s.replace(/[_.-]+/g, " ").trim();
  return t ? t[0].toUpperCase() + t.slice(1) : s;
};

const bars = (ctx: Context) => meterRuns(ctx.project?.time_signature ?? [4, 4], ctx.project?.meter_changes);

/** Beats → "bar 3" or "bar 3 beat 2" (1-based), counted in the meter's own beats as the transport does. */
export function where(beats: number, ctx: Context): string {
  const runs = bars(ctx);
  const { bar, into } = barAt(runs, beats);
  return Math.abs(into) < 1e-6 ? `bar ${bar}` : `bar ${bar} beat ${trimNum(into / sigBeat(meterAt(runs, beats)) + 1)}`;
}

/** Beats → "2 bars" / "6 beats", in bars of the meter at `at`. */
function span(beats: number, ctx: Context, at = 0): string {
  const runs = bars(ctx);
  const n = beats / barLength(runs, at);
  if (Number.isInteger(Math.round(n * 1e6) / 1e6)) return plural(Math.round(n), "bar");
  return plural(Number(trimNum(beats / sigBeat(meterAt(runs, at)))), "beat");
}

/** What an edit of an audio clip set: one thing with its value, several by their names. */
function audioEdit(f: Record<string, unknown>, clip: string, ctx: Context): string {
  const fade = (k: string, name: string): [string, string] | null => {
    const v = num(f[k]);
    return v === undefined ? null : [name, `${humanise(name)} → ${v > 0 ? span(v, ctx) : "none"} on ${clip}`];
  };
  const level = f.normalize_peak_db ?? f.normalize_loudness_db ?? f.normalize_mode;
  const said = [
    num(f.gain_db) !== undefined ? ["gain", `Gain → ${formatDb(num(f.gain_db)!)} on ${clip}`] : null,
    fade("fade_in_beats", "fade in"),
    fade("fade_out_beats", "fade out"),
    num(f.offset_seconds) !== undefined ? ["start", `Moved the audio inside ${clip}`] : null,
    str(f.fade_in_curve) ? ["fade in curve", `Fade in curve → ${humanise(str(f.fade_in_curve)!)} on ${clip}`] : null,
    str(f.fade_out_curve) ? ["fade out curve", `Fade out curve → ${humanise(str(f.fade_out_curve)!)} on ${clip}`] : null,
    typeof f.reversed === "boolean" ? ["direction", f.reversed ? `Reversed ${clip}` : `${clip} plays forwards again`] : null,
    typeof f.normalize === "boolean" ? ["level", f.normalize ? `Normalised ${clip}` : `Stopped normalising ${clip}`] : level != null ? ["level", `Changed the normalised level of ${clip}`] : null,
    typeof f.remove_dc === "boolean" ? ["DC offset", f.remove_dc ? `Removed the DC offset of ${clip}` : `Kept the DC offset of ${clip}`] : null,
  ].filter((x): x is [string, string] => x !== null);
  if (said.length === 1) return said[0][1];
  return said.length ? `Changed the ${said.map(([name]) => name).join(", ").replace(/, ([^,]*)$/, " and $1")} of ${clip}` : `Changed ${clip}`;
}

/** Whether the entry being described is of another song: what the open one holds says nothing about it. */
const inOther = (ctx: Context): boolean => ctx.seq !== undefined && elsewhere(ctx.names, ctx.seq);

/** What `id` was at the entry being described; `now` is what the project has under it. */
function asOf<T extends { name: string; kind?: string }>(id: unknown, now: T | undefined, ctx: Context): { name?: string; kind?: string } | undefined {
  const then = ctx.names && ctx.seq !== undefined ? thingAt(ctx.names, id as Id, ctx.seq) : undefined;
  if (inOther(ctx)) return then;
  return now && (!then || then.same || (!then.name && !then.kind)) ? now : then;
}

const trackName = (id: unknown, ctx: Context): string => {
  if (id === null || id === undefined) return "Master";
  return asOf(id, ctx.project?.tracks.find((x) => x.id === id), ctx)?.name ?? "a track";
};

const clipName = (id: unknown, ctx: Context): string => {
  const name = asOf(id, ctx.project?.clips.find((x) => x.id === id), ctx)?.name;
  return name ? quote(name) : "a clip";
};

/** The device with `id` in the current project, and the track holding it (null = master). */
export function findDevice(id: unknown, project: Project | null): { device: Device; track: Id | null } | null {
  if (!project) return null;
  for (const d of project.master.effects) if (d.id === id) return { device: d, track: null };
  for (const t of project.tracks) {
    if (t.instrument && t.instrument.id === id) return { device: t.instrument, track: t.id };
    for (const d of t.bus.effects) if (d.id === id) return { device: d, track: t.id };
  }
  return null;
}

const kindName = (kind: unknown, ctx: Context): string => {
  const k = str(kind) ?? "?";
  return ctx.devices.find((d) => d.kind === k)?.name ?? k;
};

const deviceAsOf = (id: unknown, ctx: Context) => asOf(id, findDevice(id, ctx.project)?.device, ctx);

const deviceName = (id: unknown, ctx: Context): string => {
  const d = deviceAsOf(id, ctx);
  // One added without a name carries its kind as its name ("fx.ms20"): that reads as the device it is.
  return d && (d.name || d.kind) ? kindName(d.name || d.kind, ctx) : "a device";
};

/** "Cutoff → 2.4 kHz", from the device's own param description when it is known. */
function paramText(deviceId: unknown, param: string, value: number, ctx: Context): string {
  const kind = deviceAsOf(deviceId, ctx)?.kind;
  const all = ctx.devices.find((d) => d.kind === kind)?.params ?? [];
  const p = all.find((x) => x.id === param);
  return p ? `${paramName(p, all)} → ${formatValue(value, p.unit, p.choices)}` : `${param} → ${trimNum(value)}`;
}

/** What a MIDI mapping or an automation lane drives, in words. */
export function mappingTarget(target: unknown, ctx: Context): string {
  const t = (target && typeof target === "object" ? target : {}) as Record<string, unknown>;
  switch (t.type) {
    case "param":
    case "device_param": {
      const kind = deviceAsOf(t.device, ctx)?.kind;
      const all = ctx.devices.find((d) => d.kind === kind)?.params ?? [];
      const param = all.find((x) => x.id === t.param);
      return `${deviceName(t.device, ctx)} ${param ? paramName(param, all) : (str(t.param) ?? "?")}`;
    }
    case "bypass":
      return `${deviceName(t.device, ctx)} bypass`;
    case "track_volume":
      return `${trackName(t.track, ctx)} volume`;
    case "track_pan":
      return `${trackName(t.track, ctx)} pan`;
    case "track_mute":
      return `${trackName(t.track, ctx)} mute`;
    case "track_solo":
      return `${trackName(t.track, ctx)} solo`;
    case "track_armed":
      return `${trackName(t.track, ctx)} arm`;
    case "master_volume":
      return "master volume";
    case "tempo":
      return "tempo";
    case "send_level":
      return `${trackName(t.track, ctx)} send to ${trackName(t.target, ctx)}`;
    default:
      return "?";
  }
}

/** What an automation lane (by id) drives, in words. */
const laneName = (id: unknown, ctx: Context): string => {
  const lane = inOther(ctx) ? undefined : ctx.project?.automation?.find((l) => l.id === id);
  return lane ? mappingTarget(lane.target, ctx) : "a lane";
};

const markerName = (id: unknown, ctx: Context): string => {
  const m = inOther(ctx) ? undefined : ctx.project?.markers.find((x) => x.id === id);
  return m ? `marker ${quote(m.name)}` : "a marker";
};

const vcaName = (id: unknown, ctx: Context): string => (inOther(ctx) ? undefined : ctx.project?.vcas?.find((v) => v.id === id)?.name) || "a VCA";

const sceneName = (id: unknown, ctx: Context): string => {
  const s = inOther(ctx) ? undefined : ctx.project?.scenes?.find((x) => x.id === id);
  return s?.name ? `mixer scene ${quote(s.name)}` : "a mixer scene";
};

const AUTOMATION_MODES: Record<string, string> = { off: "Off", read: "Read", touch: "Touch", latch: "Latch", write: "Write", trim: "Trim" };

/** What a device plays or holds besides its knobs: samples, kits, zones, patterns. */
function describeData(dev: string, key: string, value: string): string {
  const [kind, which = ""] = key.split(/\.(.*)/s);
  const sound = quote(soundName(value));
  switch (kind) {
    case "sample":
    case "folder":
    case "sfz":
    case "sf2":
      return value ? `Loaded ${sound} on ${dev}` : `Took the sound off ${dev}`;
    case "kit":
      return value ? `Loaded the kit ${sound} on ${dev}` : `Took the kit off ${dev}`;
    case "pad":
      return value ? `Put ${sound} on pad ${which} of ${dev}` : `Cleared pad ${which} of ${dev}`;
    case "zone":
    case "region":
      return value ? `Mapped ${sound} on ${dev}` : `Removed a zone from ${dev}`;
    case "plugin_state":
    case "plugin_controller_state":
      return `Changed inside ${dev}`;
    case "pattern":
      return `Changed pattern ${which} of ${dev}`.replace("  ", " ");
    default:
      return value && value.length < 40 ? `${dev} ${humanise(kind).toLowerCase()} → ${quote(basename(value))}` : `Changed the ${humanise(kind).toLowerCase()} of ${dev}`;
  }
}

/** One command in words. */
export function describeCommand(c: Command, ctx: Context): string {
  const f = c as Record<string, unknown>;
  const track = () => trackName(f.track, ctx);
  const clip = () => clipName(f.clip, ctx);
  const dev = () => deviceName(f.device, ctx);
  const onOff = (v: unknown, on: string, off: string) => (v ? on : off);
  switch (c.type) {
    case "set_project_name":
      return `Renamed the project to ${quote(str(f.name) ?? "")}`;
    case "link_soundbank":
      return `Linked the soundbank ${quote(str((f.link as { name?: unknown } | undefined)?.name) ?? "")}`;
    case "unlink_soundbank":
      return `Unlinked the soundbank ${quote(str(f.id) ?? "")}`;
    case "set_tempo":
      return `Tempo → ${trimNum(num(f.bpm) ?? 0)} BPM`;
    case "set_time_signature":
      return `Time signature → ${f.numerator}/${f.denominator}`;
    case "add_meter_change":
      return `Time signature → ${f.numerator}/${f.denominator} at ${where(num(f.beat) ?? 0, ctx)}`;
    case "remove_meter_change":
      return `Removed the meter change at ${where(num(f.beat) ?? 0, ctx)}`;
    case "set_loop_region": {
      const r = f.region as [number, number] | null;
      return r ? `Loop ${where(r[0], ctx)} → ${where(r[1], ctx)}` : "Loop off";
    }
    case "add_track":
      return `Added ${str(f.kind) ?? ""} track ${quote(str(f.name) ?? "")}`.replace("  ", " ");
    case "remove_track":
      return track() === "a track" ? "Removed a track" : `Removed track ${track()}`;
    case "rename_track":
      return `Renamed a track to ${quote(str(f.name) ?? "")}`;
    case "set_track_color":
      return `Recoloured ${track()}`;
    case "move_track":
      return `Moved ${track()} to position ${(num(f.index) ?? 0) + 1}`;
    case "set_track_volume":
      return `${track()} volume → ${formatDb(num(f.volume_db) ?? 0)}`;
    case "set_track_pan":
      return `${track()} pan → ${formatPan(num(f.pan) ?? 0)}`;
    case "set_track_delay": {
      const ms = num(f.delay_ms) ?? 0;
      return `${track()} delay → ${ms === 0 ? "none" : `${ms > 0 ? "+" : ""}${trimNum(ms)} ms`}`;
    }
    case "set_track_mute":
      return `${onOff(f.mute, "Muted", "Unmuted")} ${track()}`;
    case "set_track_solo":
      return `${onOff(f.solo, "Soloed", "Unsoloed")} ${track()}`;
    case "set_track_armed":
      return `${onOff(f.armed, "Armed", "Disarmed")} ${track()}`;
    case "set_master_volume":
      return `Master volume → ${formatDb(num(f.volume_db) ?? 0)}`;
    case "set_track_solo_safe":
      return `${onOff(f.safe, "Made solo safe:", "No longer solo safe:")} ${track()}`;
    case "set_track_link":
      return typeof f.link === "number" ? `Linked ${track()} to group ${String.fromCharCode(65 + f.link)}` : `Unlinked ${track()}`;
    case "add_vca":
      return str(f.name) ? `Added ${quote(str(f.name)!)}` : "Added a VCA";
    case "remove_vca":
      return `Removed ${vcaName(f.vca, ctx)}`;
    case "rename_vca":
      return `Renamed a VCA to ${quote(str(f.name) ?? "")}`;
    case "set_vca_volume":
      return `${vcaName(f.vca, ctx)} volume → ${formatDb(num(f.volume_db) ?? 0)}`;
    case "set_vca_mute":
      return `${onOff(f.mute, "Muted", "Unmuted")} ${vcaName(f.vca, ctx)}`;
    case "set_track_vca":
      return typeof f.vca === "number" ? `Assigned ${track()} to ${vcaName(f.vca, ctx)}` : `Took ${track()} off its VCA`;
    case "save_mixer_scene":
      return f.scene == null ? (str(f.name) ? `Saved mixer scene ${quote(str(f.name)!)}` : "Saved a mixer scene") : `Updated ${sceneName(f.scene, ctx)}`;
    case "recall_mixer_scene":
      return `Recalled ${sceneName(f.scene, ctx)}`;
    case "rename_mixer_scene":
      return `Renamed a mixer scene to ${quote(str(f.name) ?? "")}`;
    case "remove_mixer_scene":
      return `Removed a mixer scene`;
    case "set_track_icon":
      return f.icon ? `${track()} icon → ${str(f.icon)}` : `${track()} icon → auto`;
    case "set_channel_mono":
      return `${f.track == null ? "Master" : track()} ${onOff(f.mono, "in mono", "in stereo")}`;
    case "set_track_trim":
      return `${track()} trim → ${formatDb(num(f.trim_db) ?? 0)}`;
    case "set_track_phase":
      return `${onOff(f.invert, "Flipped the polarity of", "Restored the polarity of")} ${track()}`;
    case "set_track_width":
      return `${track()} width → ${Math.round((num(f.width) ?? 1) * 100)}%`;
    case "set_pan_law":
      return `Pan law → ${PAN_LAWS.find((l) => l.value === f.law)?.label ?? str(f.law) ?? "?"}`;
    case "set_instrument":
      return `${track()} instrument → ${kindName(f.kind, ctx)}`;
    case "add_effect":
      return `Added ${kindName(f.kind, ctx)} to ${trackName(f.track, ctx)}`;
    case "remove_device":
      return `Removed ${dev()}`;
    case "move_effect":
      return `Moved ${dev()} to slot ${(num(f.index) ?? 0) + 1}`;
    case "set_param":
      return `${dev()} ${paramText(f.device, str(f.param) ?? "?", num(f.value) ?? 0, ctx)}`;
    case "set_params": {
      const ps = Object.entries((f.params ?? {}) as Record<string, number>);
      if (ps.length === 1) return `${dev()} ${paramText(f.device, ps[0][0], ps[0][1], ctx)}`;
      return `${dev()}: set ${plural(ps.length, "parameter")}`;
    }
    case "set_bypass":
      return `${onOff(f.bypass, "Bypassed", "Enabled")} ${dev()}`;
    case "set_device_data":
      return describeData(dev(), str(f.key) ?? "", str(f.value) ?? "");
    case "add_midi_clip":
      return `Added a MIDI clip on ${track()} at ${where(num(f.start) ?? 0, ctx)} (${span(num(f.length) ?? 0, ctx, num(f.start))})`;
    case "add_audio_clip":
      return `Added audio ${quote(str(f.name) || soundName(str(f.source) ?? ""))} on ${track()} at ${where(num(f.start) ?? 0, ctx)}`;
    case "move_clip":
      return `Moved ${clip()} to ${where(num(f.start) ?? 0, ctx)}${f.track != null ? ` on ${track()}` : ""}`;
    case "resize_clip":
      return `Resized ${clip()} to ${span(num(f.length) ?? 0, ctx)}`;
    case "rename_clip":
      return `Renamed a clip to ${quote(str(f.name) ?? "")}`;
    case "duplicate_clip":
      return `Duplicated ${clip()}${num(f.start) !== undefined ? ` to ${where(num(f.start)!, ctx)}` : ""}`;
    case "remove_clip":
      return `Removed ${clip()}`;
    case "add_notes": {
      const ns = (f.notes ?? []) as { pitch: number }[];
      const names = ns.length <= 4 ? ` (${ns.map((n) => pitchName(n.pitch)).join(" ")})` : "";
      return `Added ${plural(ns.length, "note")} to ${clip()}${names}`;
    }
    case "update_note": {
      const parts: string[] = [];
      if (num(f.pitch) !== undefined) parts.push(`pitch ${pitchName(num(f.pitch)!)}`);
      if (num(f.start) !== undefined) parts.push(`start ${where(num(f.start)!, ctx)}`);
      if (num(f.length) !== undefined) parts.push(`length ${trimNum(num(f.length)!)} beats`);
      if (num(f.velocity) !== undefined) parts.push(`velocity ${Math.round(num(f.velocity)! * 100)}%`);
      return `Edited a note in ${clip()}${parts.length ? `: ${parts.join(", ")}` : ""}`;
    }
    case "remove_notes":
      return `Removed ${plural(((f.notes ?? []) as unknown[]).length, "note")} from ${clip()}`;
    case "set_notes_muted":
      return `${f.muted ? "Muted" : "Unmuted"} ${plural(((f.notes ?? []) as unknown[]).length, "note")} in ${clip()}`;
    case "set_notes":
      return `Replaced the notes of ${clip()} (${plural(((f.notes ?? []) as unknown[]).length, "note")})`;
    case "record_midi": {
      const takes = (f.takes ?? []) as unknown[][];
      const notes = takes.length ? takes[takes.length - 1].length : 0;
      const on = `${track()} at ${where(num(f.start) ?? 0, ctx)}`;
      if (f.mode === "takes") return takes.length > 1 ? `Recorded ${takes.length} takes on ${on}` : `Recorded a take on ${on} (${plural(notes, "note")})`;
      if (f.mode === "replace") return `Recorded over ${on} (${plural(notes, "note")})`;
      const passes = takes.length > 1 ? `, ${plural(takes.length, "take")}` : "";
      return `Recorded ${plural(notes, "note")} on ${on}${passes}`;
    }
    case "record_audio": {
      const takes = ((f.takes ?? []) as unknown[]).length;
      return `Recorded audio on ${track()} at ${where(num(f.start) ?? 0, ctx)} (${span(num(f.length) ?? 0, ctx, num(f.start))}${takes > 1 ? `, ${plural(takes, "take")}` : ""})`;
    }
    case "select_take":
      return `Picked a take of ${clip()}`;
    case "remove_take":
      return `Removed a take of ${clip()}`;
    case "rename_take":
      return `Renamed a take of ${clip()} to ${quote(String(f.name ?? ""))}`;
    case "flatten_takes":
      return `Flattened the takes of ${clip()}`;
    case "comp_takes":
      return `Comped ${clip()} from ${plural(((f.segments ?? []) as unknown[]).length, "part")}`;
    case "add_midi_mapping":
      return `Mapped CC ${num(f.cc) ?? "?"} to ${mappingTarget(f.target, ctx)}`;
    case "remove_midi_mapping":
      return "Removed a MIDI mapping";
    case "set_metronome": {
      const m = (f.metronome ?? {}) as Record<string, unknown>;
      return `Metronome ${m.enabled ? "on" : "off"}`;
    }
    case "split_clip":
      return `Split ${clip()} at ${where(num(f.at) ?? 0, ctx)}`;
    case "join_clips":
      return `Joined ${plural(((f.clips ?? []) as unknown[]).length, "clip")}`;
    case "link_clips":
      return `Linked ${plural(((f.clips ?? []) as unknown[]).length, "clip")}`;
    case "make_clip_unique":
      return `Made ${clip()} unique`;
    case "transform_notes": {
      const t = (f.transform ?? {}) as Record<string, unknown>;
      const n = ((f.notes ?? []) as unknown[]).length;
      const which = n ? plural(n, "note") : "the notes";
      const what: Record<string, string> = {
        transpose: `Transposed ${which} of ${clip()} by ${num(t.semitones) ?? 0} semitones`,
        quantize: `Quantised ${which} of ${clip()} to ${trimNum(num(t.grid) ?? 0)} beats`,
        legato: `Made ${which} of ${clip()} legato`,
        scale_velocity: `Scaled the velocity of ${which} in ${clip()} by ${trimNum(num(t.factor) ?? 1)}`,
        reverse: `Reversed ${which} of ${clip()}`,
        stretch: `Stretched ${which} of ${clip()} by ${trimNum(num(t.factor) ?? 1)}`,
      };
      return what[str(t.op) ?? ""] ?? `Transformed ${which} of ${clip()}`;
    }
    case "clear_range":
      return `Cleared ${where(num(f.start) ?? 0, ctx)} to ${where(num(f.end) ?? 0, ctx)} on ${plural(((f.tracks ?? []) as unknown[]).length, "track")}`;
    case "remove_range":
      return `Ripple-deleted ${where(num(f.start) ?? 0, ctx)} to ${where(num(f.end) ?? 0, ctx)} on ${plural(((f.tracks ?? []) as unknown[]).length, "track")}`;
    case "copy_range":
      return `Copied ${where(num(f.start) ?? 0, ctx)} to ${where(num(f.end) ?? 0, ctx)} of ${plural(((f.tracks ?? []) as unknown[]).length, "track")} to ${where(num(f.to) ?? 0, ctx)}`;
    case "insert_time":
      return `Inserted ${span(num(f.length) ?? 0, ctx, num(f.at))} at ${where(num(f.at) ?? 0, ctx)}`;
    case "remove_time":
      return `Removed time from ${where(num(f.start) ?? 0, ctx)} to ${where(num(f.end) ?? 0, ctx)}`;
    case "duplicate_time":
      return `Repeated ${where(num(f.start) ?? 0, ctx)} to ${where(num(f.end) ?? 0, ctx)}`;
    case "move_time":
      return `Moved ${where(num(f.start) ?? 0, ctx)} to ${where(num(f.end) ?? 0, ctx)} to ${where(num(f.to) ?? 0, ctx)}`;
    case "set_project_info":
      return "Changed the project's info";
    case "add_marker":
      return `Added ${str(f.name) ? `marker ${quote(str(f.name)!)}` : "a marker"} at ${where(num(f.beat) ?? 0, ctx)}`;
    case "move_marker":
      return `Moved ${markerName(f.marker, ctx)} to ${where(num(f.beat) ?? 0, ctx)}`;
    case "rename_marker":
      return `Renamed a marker to ${quote(str(f.name) ?? "")}`;
    case "set_marker_color":
      return `Recoloured ${markerName(f.marker, ctx)}`;
    case "remove_marker":
      return "Removed a marker";
    case "add_tempo_change":
      return `Tempo → ${trimNum(num(f.bpm) ?? 0)} BPM at ${where(num(f.beat) ?? 0, ctx)}`;
    case "remove_tempo_change":
      return `Removed the tempo change at ${where(num(f.beat) ?? 0, ctx)}`;
    case "duplicate_track":
      return `Duplicated ${track()}`;
    case "group_tracks":
      return `Grouped ${plural(((f.tracks ?? []) as unknown[]).length, "track")}${str(f.name) ? ` as ${quote(str(f.name)!)}` : ""}`;
    case "set_track_group":
      return f.group == null ? `Took ${track()} out of its group` : `Put ${track()} in ${trackName(f.group, ctx)}`;
    case "freeze_track":
      return `Froze ${track()}`;
    case "unfreeze_track":
      return `Unfroze ${track()}`;
    case "bounce_to_track":
      return `Bounced ${plural(((f.tracks ?? []) as unknown[]).length, "track")} to audio`;
    case "set_send":
      return `${track()} send to ${trackName(f.target, ctx)} → ${formatDb(num(f.level_db) ?? 0)}`;
    case "remove_send":
      return `Removed ${track()}'s send to ${trackName(f.target, ctx)}`;
    case "set_sidechain":
      return f.source == null ? `${dev()} sidechain off` : `${dev()} sidechain from ${trackName(f.source, ctx)}`;
    case "move_effect_to_track":
      return `Moved ${dev()} to ${track()}`;
    case "trim_clip_start":
      return `Trimmed the start of ${clip()} to ${where(num(f.start) ?? 0, ctx)}`;
    case "set_controller_lane":
      return `Drew a controller lane in ${clip()}`;
    case "set_audio_clip":
    case "set_audio_clip_props":
      return audioEdit(f, clip(), ctx);
    case "set_clip_gain_envelope":
      return `Drew the gain of ${clip()}`;
    case "set_audio_pitch":
      return num(f.transpose) !== undefined ? `Pitched ${clip()} by ${plural(Number(trimNum(num(f.transpose)!)), "semitone")}` : num(f.cents) !== undefined ? `Tuned ${clip()} by ${plural(Number(trimNum(num(f.cents)!)), "cent")}` : `Changed the pitch of ${clip()}`;
    case "set_audio_warp":
      return f.enabled === true ? `Warped ${clip()} to the tempo` : f.enabled === false ? `Stopped warping ${clip()}` : str(f.mode) ? `Stretch → ${humanise(str(f.mode)!)} on ${clip()}` : num(f.original_bpm) !== undefined ? `Original tempo → ${trimNum(num(f.original_bpm)!)} BPM on ${clip()}` : `Changed the warping of ${clip()}`;
    case "add_warp_marker":
      return `Added a warp marker in ${clip()}`;
    case "move_warp_marker":
      return `Moved a warp marker in ${clip()}`;
    case "remove_warp_marker":
      return `Removed a warp marker from ${clip()}`;
    case "relink_audio":
      return `Relinked ${quote(basename(str(f.to) ?? ""))}`;
    case "add_automation_lane":
      return `Automated ${mappingTarget(f.target, ctx)}`;
    case "remove_automation_lane":
      return "Removed an automation lane";
    case "add_automation_point":
    case "set_automation_points":
    case "remove_automation_points":
    case "thin_automation":
      return `Edited the automation of ${laneName(f.lane, ctx)}`;
    case "write_automation":
      return `Recorded automation of ${mappingTarget(f.target, ctx)}`;
    case "set_automation_enabled":
      return `${onOff(f.enabled, "Turned on", "Turned off")} the automation of ${laneName(f.lane, ctx)}`;
    case "set_automation_mode":
      return `${track()} automation mode → ${AUTOMATION_MODES[str(f.mode) ?? ""] ?? str(f.mode) ?? "?"}`;
    case "set_clip_envelope":
      return `Drew an envelope in ${clip()}`;
    case "remove_clip_envelope":
      return `Removed an envelope from ${clip()}`;
    default:
      return humanise(c.type);
  }
}

/** A sound macro: "Made Mono brighter", "Made Bass a bit warmer and wider", "Set Plate to 70% more space". */
function describeMacro(d: Record<string, unknown>, ctx: Context): string {
  const word = (str(d.phrase) ?? str(d.adjective) ?? "different").replace(/_/g, " ");
  const target =
    d.device !== undefined
      ? deviceName(d.device, ctx)
      : d.track !== undefined
        ? trackName(d.track, ctx)
        : d.master
          ? "the master"
          : Array.isArray(d.kinds) && d.kinds.length
            ? d.kinds.map((k) => kindName(k, ctx)).join(", ")
            : "the sound";
  const to = num(d.to);
  if (to !== undefined) return `Set ${target} to ${Math.round(to * 100)}% ${word}`;
  const amount = num(d.amount) ?? 1;
  const how = amount === 1 || str(d.phrase) ? "" : amount === 0.5 ? " (half a step)" : amount < 0 ? ` (the other way, ×${trimNum(-amount)})` : ` (×${trimNum(amount)})`;
  return `Made ${target} ${word}${how}`;
}

function describeEvent(what: string, detail: unknown, ctx: Context): string {
  const d = (detail && typeof detail === "object" ? detail : {}) as Record<string, unknown>;
  const beats = num(d.from_beats) ?? num(d.at_beats) ?? num(d.beats) ?? num(d.position_beats);
  switch (what) {
    case "play": {
      const loop = Array.isArray(d.loop_region) ? d.loop_region.map(num) : [];
      const looped = loop.length === 2 && loop[0] !== undefined && loop[1] !== undefined;
      const from = beats !== undefined ? `Played from ${where(beats, ctx)}` : "Played";
      return looped ? `${from}, looping ${where(loop[0]!, ctx)} to ${where(loop[1]!, ctx)}` : from;
    }
    case "metronome":
      return d.enabled === false ? "Metronome off" : "Metronome on";
    case "stop":
      return beats !== undefined ? `Stopped at ${where(Math.floor(beats + 1e-6), ctx)}` : "Stopped";
    case "seek":
      return beats !== undefined ? `Jumped to ${where(beats, ctx)}` : "Jumped";
    case "loop":
      return d.enabled === false ? "Loop off (listening)" : "Loop on (listening)";
    case "audition":
      return num(d.pitch) !== undefined ? `Auditioned ${pitchName(num(d.pitch)!)}` : "Auditioned a note";
    case "preset_load":
      return `Loaded preset ${quote(str(d.preset) ?? "?")}${d.device !== undefined ? ` on ${deviceName(d.device, ctx)}` : ""}`;
    case "macro":
      return describeMacro(d, ctx);
    case "preset_browse":
      return `Browsed presets of ${kindName(d.kind, ctx)}`;
    case "solo_listen":
      return `Soloed ${trackName(d.track, ctx)} to listen`;
    case "device_browse":
      return `Previewed ${kindName(d.kind, ctx)}`;
    case "render": {
      const exported = ({ export_mix: "the mix", export_stems: "the stems", export_sections: "the sections" } as Record<string, string>)[str(d.kind) ?? ""];
      if (exported) return `Exported ${exported}${str(d.path) ? ` to ${quote(basename(str(d.path)!))}` : ""}`;
      const secs = num(d.seconds);
      return secs !== undefined ? `Rendered ${trimNum(Math.round(secs * 10) / 10)} s of the mix` : "Rendered the mix";
    }
    case "logging_paused":
      return "Paused logging";
    case "logging_resumed":
      return "Resumed logging";
    case "log_forgotten": {
      // The detail also carries a project snapshot; only the count is worth a line.
      const n = num(d.entries);
      return n !== undefined ? `Forgot ${plural(n, "action")}` : "Forgot some actions";
    }
    case "agent_accepted":
    case "agent_rejected": {
      const n = num(d.edits);
      const whose = str(d.agent) ? `${str(d.agent)}'s` : "an agent's";
      return `${what === "agent_accepted" ? "Accepted" : "Rejected"} ${whose} ${n !== undefined ? plural(n, "edit") : "edits"}`;
    }
    case "session_start":
      return "Session started";
    case "session_end":
      return "Session ended";
    case "project_loaded":
      return str(d.path) ? `Opened ${quote(basename(str(d.path)!))}` : str(d.name) ? `Opened ${quote(str(d.name)!)}` : "Opened a project";
    case "project_saved":
      return str(d.path) ? `Saved ${quote(basename(str(d.path)!))}` : "Saved the project";
    case "export_midi":
      return str(d.path) ? `Exported MIDI ${quote(basename(str(d.path)!))}` : "Exported MIDI";
    case "export_wav":
      return str(d.path) ? `Exported audio ${quote(basename(str(d.path)!))}` : "Exported audio";
    case "record_start":
      return "Started recording";
    case "recording":
      return "Stopped recording";
    case "agent_request":
      return str(d.text) ? `Asked the agent ${quote(str(d.text)!)}` : "Asked the agent";
    case "version_restored":
    case "project_reverted":
      return what === "project_reverted" ? "Went back to the saved project" : "Went back to a previous version";
    case "unsaved_work_recovered":
      return "Recovered unsaved work";
    case "unsaved_work_discarded":
      return "Discarded an autosave";
    case "project_copy_saved":
      return str(d.path) ? `Saved a copy as ${quote(basename(str(d.path)!))}` : "Saved a copy";
    case "sample_preview":
      return `Listened to ${quote(str(d.sample) ?? "a sample")}`;
    case "sample_place":
      return `Placed ${quote(str(d.sample) ?? "a sample")} at ${where(num(d.at) ?? 0, ctx)}`;
    case "sample_load":
      return `Loaded ${quote(str(d.sample) ?? "a sample")} on ${deviceName(d.device, ctx)}`;
    case "kit_load":
    case "multisample_load":
      return `Loaded ${quote(str(d.folder) ?? "a folder")} on ${deviceName(d.device, ctx)}`;
    case "preset_audition":
      return `Listened to preset ${quote(str(d.preset) ?? "?")}`;
    case "midi_place":
    case "midi_import":
    case "audio_import":
    case "project_import":
    case "dawproject_import":
      return `Imported ${quote(str(d.file) ?? "a file")}`;
    case "dawproject_export":
      return "Exported a DAWproject";
    case "musicxml_export":
      return "Exported the score";
    case "project_open":
    case "demo_open":
      return str(d.path) ? `Opened ${quote(basename(str(d.path)!))}` : str(d.name) ? `Opened demo ${quote(str(d.name)!)}` : "Opened a demo song";
    case "project_new":
      return "Started an empty project";
    case "project_copy_save":
      return `Saved a copy as ${quote(basename(str(d.path) ?? ""))}`;
    case "template_new":
      return `New from template ${quote(str(d.template) ?? "?")}`;
    case "template_saved":
      return `Saved the template ${quote(str(d.name) ?? "?")}`;
    case "version_restore":
      return "Went back to a previous version";
    case "unsaved_work_recover":
      return "Recovered unsaved work";
    case "media_relink":
      return `Relinked ${plural(num(d.links) ?? 1, "audio file")}`;
    case "monitor":
      return `Input monitoring ${d.on === false ? "off" : "on"}`;
    case "audio_settings":
      return "Changed the audio settings";
    case "audio_output":
      return `Audio output → ${str(d.device) ?? "the system's"}`;
    case "audio_backend":
      return `Audio system → ${str(d.host) ?? "default"}`;
    case "profile":
      return str(d.to) ? `Performance → ${humanise(str(d.to)!)}` : "Changed the performance setting";
    case "midi_connect":
      return `Connected ${quote(str(d.port) ?? "a MIDI port")}`;
    case "controller_assign":
      return str(d.script) ? `Set ${quote(str(d.port) ?? "a controller")} to use ${quote(str(d.script)!)}` : `Changed the script of ${quote(str(d.port) ?? "a controller")}`;
    case "controller_velocity":
      return `Changed how ${quote(str(d.port) ?? "a controller")} feels the keys`;
    case "controller_script_save":
      return `Saved the controller script ${quote(str(d.id) ?? "?")}`;
    case "plugin_editor_opened":
      return `Opened the window of ${deviceName(d.device, ctx)}`;
    case "plugin_preset_saved":
      return `Saved preset ${quote(str(d.preset) ?? "?")} of ${deviceName(d.device, ctx)}`;
    case "load_vst3_preset":
      return `Loaded preset ${quote(str(d.preset) ?? "?")} on ${deviceName(d.device, ctx)}`;
    case "reload_plugin":
      return `Restarted ${deviceName(d.device, ctx)}`;
    case "track_preset_load":
      return `Added a track from ${quote(str(d.preset) ?? "a preset")}`;
    case "unused_audio_removed": {
      const n = Array.isArray(d.paths) ? d.paths.length : undefined;
      return n ? `Deleted ${plural(n, "unused audio file")}` : "Deleted unused audio files";
    }
    case "export_dawproject":
      return "Exported a DAWproject";
    case "export_musicxml":
      return "Exported the score";
    case "soundbank_added":
      return `Added the soundbank ${quote(str(d.name) ?? str(d.id) ?? "?")}`;
    case "soundbank_download":
      return `Started to download the soundbank ${quote(str(d.id) ?? "?")}`;
    case "soundbank_discovery":
      return "Searched for free soundbanks";
    case "soundbank_removed":
      return `Removed the soundbank ${quote(str(d.id) ?? "?")}`;
    case "analysis":
      return num(d.bpm) !== undefined ? `Measured a tempo of ${trimNum(Math.round(num(d.bpm)! * 10) / 10)} BPM` : "Analysed the sound";
    case "agent_request_withdrawn":
      return str(d.text) ? `Took back ${quote(str(d.text)!)}` : "Took back a request";
    case "agent_request_handled":
      return str(d.reply) ? `Answered: ${quote(str(d.reply)!)}` : "Answered a request";
    case "taste_corrected":
      return "Corrected the taste profile";
    case "feedback":
      return `Said ${quote(str(d.text) ?? "")}`;
    default:
      return humanise(what);
  }
}

/** A log entry in words. */
export function describe(e: ActionEntry, now: Context): string {
  // What it cannot name opens some lines: "A track volume → -6.0 dB".
  return said(e, now).replace(/^a (?=(track|clip|device|VCA) )/, "A ");
}

function said(e: ActionEntry, now: Context): string {
  const ctx = { ...now, seq: e.seq };
  switch (e.action) {
    case "command":
      // A scene stored without a name got one from the studio: it is found by its id.
      if (e.command?.type === "save_mixer_scene" && e.command.scene == null && !e.command.name) return `Saved ${sceneName(e.outcome?.created?.[0], ctx)}`;
      return e.command ? describeCommand(e.command, ctx) : "Edit";
    case "rejected":
      return `Rejected: ${e.command ? describeCommand(e.command, ctx) : "edit"}${e.error ? ` (${plainError(e.error).replace(/\.$/, "")})` : ""}`;
    case "undo":
      return "Undo";
    case "redo":
      return "Redo";
    case "event":
      return describeEvent(e.what ?? "event", e.detail, ctx);
    default:
      return humanise(String(e.action));
  }
}

/** What an entry points at, for selecting it from the log. */
export function targetOf(e: ActionEntry, project: Project | null): Target {
  const c = (e.command ?? {}) as Record<string, unknown>;
  const t: Target = {};
  const d = (e.detail && typeof e.detail === "object" ? e.detail : {}) as Record<string, unknown>;
  const device = num(c.device) ?? num(d.device);
  if (device !== undefined) {
    t.device = device;
    const owner = findDevice(device, project);
    if (owner && owner.track !== null) t.track = owner.track;
  }
  const clip = num(c.clip);
  if (clip !== undefined) {
    t.clip = clip;
    const owner = project?.clips.find((x) => x.id === clip);
    if (owner) t.track = owner.track;
  }
  const track = num(c.track) ?? num(d.track);
  if (track !== undefined) t.track = track;
  // What it created: a new track or clip.
  const created = e.outcome?.created?.[0];
  if (created !== undefined && e.command?.type === "add_track") t.track = created;
  if (created !== undefined && (e.command?.type === "add_midi_clip" || e.command?.type === "add_audio_clip" || e.command?.type === "duplicate_clip")) t.clip = created;
  return t;
}

// ---- Filtering and grouping ----------------------------------------------------------------

export type Kind = "edit" | "history" | "event" | "rejected";

export const kindOf = (e: ActionEntry): Kind =>
  e.action === "command" ? "edit" : e.action === "rejected" ? "rejected" : e.action === "event" ? "event" : "history";

export interface Filter {
  /** "all", "human", "agent", or an agent's name. */
  actor: string;
  kinds: ReadonlySet<Kind>;
  text: string;
}

export function matches(e: ActionEntry, line: string, f: Filter): boolean {
  if (f.actor === "human" && e.actor.kind !== "human") return false;
  if (f.actor === "agent" && e.actor.kind !== "agent") return false;
  if (f.actor !== "all" && f.actor !== "human" && f.actor !== "agent" && e.actor.name !== f.actor) return false;
  if (!f.kinds.has(kindOf(e))) return false;
  return !f.text.trim() || matchesQuery(haystack(e, line), f.text);
}

const NOTE_PARTS = ["pitch", "start", "length", "velocity"] as const;
const TRACK_SWITCH: Partial<Record<Command["type"], [flag: string, on: string, off: string]>> = {
  set_track_mute: ["mute", "Muted", "Unmuted"],
  set_track_solo: ["solo", "Soloed", "Unsoloed"],
  set_track_armed: ["armed", "Armed", "Disarmed"],
};
const CLIP_VERB: Partial<Record<Command["type"], string>> = {
  move_clip: "Moved",
  resize_clip: "Resized",
  trim_clip_start: "Trimmed the start of",
  duplicate_clip: "Duplicated",
  remove_clip: "Removed",
  split_clip: "Split",
  rename_clip: "Renamed",
};

/** Commands with the same key in one step are one action on several things: notes of a clip, clips, tracks. */
export function manyKey(c: Command | undefined): string | null {
  if (!c) return null;
  const f = c as Record<string, unknown>;
  if (c.type === "update_note") return `${c.type}|${f.clip}`;
  if (c.type === "rename_clip") return `${c.type}|${f.name}`;
  if (CLIP_VERB[c.type]) return c.type;
  const sw = TRACK_SWITCH[c.type];
  return sw ? `${c.type}|${!!f[sw[0]]}` : null;
}

/** Several commands of one `manyKey` in one line: "Edited 16 notes in “Riff”: pitch". */
export function describeMany(commands: readonly Command[], ctx: Context): string {
  const c = commands[0];
  const f = c as Record<string, unknown>;
  const n = commands.length;
  if (c.type === "update_note") {
    const parts = NOTE_PARTS.filter((k) => commands.some((x) => num((x as Record<string, unknown>)[k]) !== undefined));
    return `Edited ${plural(n, "note")} in ${clipName(f.clip, ctx)}${parts.length ? `: ${parts.join(", ")}` : ""}`;
  }
  // Cuts at different places are one clip sliced: each cuts on from the piece the last one left.
  if (c.type === "split_clip" && commands.some((x) => (x as Record<string, unknown>).at !== f.at)) return `Cut ${clipName(f.clip, ctx)} into ${n + 1} pieces`;
  const sw = TRACK_SWITCH[c.type];
  if (c.type === "rename_clip") return `Renamed ${plural(n, "clip")} to ${quote(str(f.name) ?? "")}`;
  return sw ? `${f[sw[0]] ? sw[1] : sw[2]} ${plural(n, "track")}` : `${CLIP_VERB[c.type]} ${plural(n, "clip")}`;
}

/** The entry at `i` (oldest first) with those before it that did the same to other things in the same step, newest first. */
export function oneAction(entries: readonly ActionEntry[], i: number): ActionEntry[] {
  const out = [entries[i]];
  const many = entries[i].action === "command" ? manyKey(entries[i].command) : null;
  while (many && i > 0 && entries[i - 1].action === "command" && sameStep(entries[i - 1], entries[i]) && manyKey(entries[i - 1].command) === many) out.push(entries[--i]);
  return out;
}

/** What `oneAction` found, in one line. */
export function describeAction(step: readonly ActionEntry[], ctx: Context): string {
  if (step.length === 1) return describe(step[0], ctx);
  // The commands in the order they ran: the first one's clip or track leads.
  return describeMany([...step].reverse().flatMap((e) => (e.command ? [e.command] : [])), ctx);
}

/** The undo step of `commands` commands that began with entry `seq`, in one line; null when the log read in does not have it. */
export function describeStep(entries: readonly ActionEntry[], seq: number, commands: number, ctx: Context): string | null {
  const at = entries.findIndex((e) => e.seq === seq);
  if (at < 0) return null;
  const last = at + commands - 1;
  const step = last < entries.length ? oneAction(entries, last) : [];
  // One action on several things says so; of a mixed step the first command stands for it.
  return step.length === commands ? describeAction(step, ctx) : `${describe(entries[at], ctx)} + ${commands - 1} more`;
}

/** Two entries are "the same action again" (a knob tweaked twice) when this key matches. */
export function repeatKey(e: ActionEntry): string {
  const c = (e.command ?? {}) as Record<string, unknown>;
  // A clip's gain is not its fade: what such an edit sets is part of what it did.
  const params =
    e.command?.type === "set_params"
      ? Object.keys((c.params ?? {}) as object).sort().join(",")
      : /^set_audio_/.test(e.command?.type ?? "")
        ? Object.keys(c).filter((k) => c[k] != null).sort().join(",")
        : "";
  // An event is the same again when it is about the same thing: a request in other words, another
  // song or a preset on another device is not. Sounds and presets tried one after the other are.
  const d = (e.action === "event" ? (e.detail ?? {}) : {}) as Record<string, unknown>;
  const about = [d.device, d.track, d.text, d.reply, d.path, d.file, d.demo, d.template].join("|");
  return [about, e.actor.kind, e.actor.name, e.action, e.command?.type ?? e.what ?? "", c.track, c.clip, c.device, c.param, c.key, c.note, c.kind, c.name, params, c.region === null].join("|");
}

export interface Row {
  entry: ActionEntry;
  line: string;
  /** How many consecutive identical actions this row stands for (one on several notes or clips is one). */
  count: number;
  /** The entries of those actions, newest first (`entry` is the first). */
  entries: ActionEntry[];
  /** The oldest of those (the entry itself when `count` is 1). */
  oldest: ActionEntry;
}

/** What each of these events notes is an edit the log has as well: a click on S, a loop drawn. */
const TWINS: Record<string, Command["type"]> = { solo_listen: "set_track_solo", loop: "set_loop_region" };

/** Whether entry `i` only repeats the edit right beside it: one click, noted once for taste and once as the edit. */
function repeatsEdit(entries: readonly ActionEntry[], i: number): boolean {
  const e = entries[i];
  const twin = e.action === "event" ? TWINS[e.what ?? ""] : undefined;
  if (!twin) return false;
  return [entries[i - 1], entries[i + 1]].some((n) => n?.action === "command" && n.command?.type === twin && n.actor.name === e.actor.name && Math.abs(n.at_ms - e.at_ms) < 2000);
}

/** Events that say how a song came to be open. Each follows the `project_loaded` of the same opening. */
const OPENINGS = new Set(["project_open", "project_new", "demo_open", "template_new", "version_restored", "version_restore", "project_reverted", "unsaved_work_recovered", "unsaved_work_recover"]);

/** Whether entry `i` is an opening that the next entry tells again, in better words: one song opened is one line. */
function toldByNext(entries: readonly ActionEntry[], i: number): boolean {
  const e = entries[i];
  const n = entries[i + 1];
  if (e.action !== "event" || !(e.what === "project_loaded" || OPENINGS.has(e.what ?? ""))) return false;
  return n?.action === "event" && OPENINGS.has(n.what ?? "") && n.actor.name === e.actor.name && n.at_ms - e.at_ms < 10_000;
}

/**
 * Newest first. What one step did to several notes, clips or tracks is one row, and so are
 * consecutive repeats of an action (showing the newest).
 */
export function rows(entries: readonly ActionEntry[], ctx: Context, f: Filter): Row[] {
  const out: Row[] = [];
  let lastKey = "";
  for (let i = entries.length - 1; i >= 0; i--) {
    const line = describe(entries[i], ctx);
    if (!matches(entries[i], line, f) || (f.kinds.has("edit") && repeatsEdit(entries, i)) || toldByNext(entries, i)) continue;
    const step = oneAction(entries, i);
    const many = manyKey(entries[i].command);
    i -= step.length - 1;
    const e = step[0];
    const key = step.length > 1 ? `${e.actor.name}|${many}|many` : repeatKey(e);
    const oldest = step[step.length - 1];
    if (out.length && key === lastKey) {
      const r = out[out.length - 1];
      r.count++;
      r.entries.push(...step);
      r.oldest = oldest;
    } else {
      out.push({ entry: e, line: step.length > 1 ? describeAction(step, ctx) : line, count: 1, entries: step, oldest });
    }
    lastKey = key;
  }
  return out;
}

/** Agent names seen in the log, sorted. */
export const agentNames = (entries: readonly ActionEntry[]): string[] =>
  [...new Set(entries.filter((e) => e.actor.kind === "agent").map((e) => e.actor.name))].sort();

// ---- Taste signals -------------------------------------------------------------------------

export interface Stats {
  /** Edits per actor name ("human" for the human). */
  edits: Record<string, number>;
  /** Agent steps the human undid (each counted once): the clearest "not my taste" signal. */
  undoneAgent: number;
  events: number;
}

/**
 * Edit counts by actor and how often the human undid an agent's edit.
 *
 * Undo works on steps: a batch logs one entry per command but undoes as one, and the log has no
 * batch marker, so consecutive commands from the same actor and source in the same millisecond
 * count as one step (the rule `studio-log`'s replay uses). A new step clears the redo stack.
 */
export function stats(entries: readonly ActionEntry[]): Stats {
  const out: Stats = { edits: {}, undoneAgent: 0, events: 0 };
  const undo: ActionEntry[] = [];
  const redo: ActionEntry[] = [];
  const undone = new Set<ActionEntry>();
  let last: ActionEntry | null = null;
  for (const e of entries) {
    if (e.action === "command") {
      out.edits[e.actor.name] = (out.edits[e.actor.name] ?? 0) + 1;
      const continues = last !== null && sameStep(last, e);
      if (!continues) {
        undo.push(e);
        redo.length = 0;
      }
      last = e;
      continue;
    }
    last = null;
    if (e.action === "undo") {
      const step = undo.pop();
      if (!step) continue;
      redo.push(step);
      if (step.actor.kind === "agent" && e.actor.kind === "human" && !undone.has(step)) {
        undone.add(step);
        out.undoneAgent++;
      }
    } else if (e.action === "redo") {
      const step = redo.pop();
      if (step) undo.push(step);
    } else if (e.action === "event") out.events++;
  }
  return out;
}

/** Entries as JSON lines (the log's own format), for export. */
export const toJsonl = (entries: readonly ActionEntry[]): string => entries.map((e) => JSON.stringify(e)).join("\n") + (entries.length ? "\n" : "");
