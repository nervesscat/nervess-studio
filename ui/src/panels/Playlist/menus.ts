// Context menus for the playlist's track headers and clips. Pure: every edit is a command
// handed to `run`; anything that is not an edit goes through the other callbacks.

import { linkItems, type Ask } from "./linkMenu";
import type { Clip, Command, Track } from "../../api/types";
import { SEPARATOR, tidyEntries, type MenuEntry } from "../../overlays/ContextMenu/menu";
import { roundBeats, snapTo } from "../../lib/time";
import { canSplit } from "./edit";
import { audioToolItems, type RunAudioTool } from "./audioToolMenu";
import { DEFAULT_PROPS, FADE_CURVES, propsCommand, type PropsChange } from "../AudioClip/geometry";
import { deleteTrackAsk } from "../../lib/deleteTrack";
import { formatDelay } from "../../lib/trackDelay";

export interface TrackMenuDeps {
  run: (...cmds: Command[]) => void;
  /** Starts the header's inline rename. */
  rename: () => void;
  /** Tracks stand side by side (the mixer): they move left and right, not up and down. */
  across?: boolean;
  /** Copies the track (devices, clips, mixer) below itself; `duplicateKeys` is its shortcut. */
  duplicate?: () => void;
  duplicateKeys?: string;
  /** Opens a device in the rack. */
  openDevice: (device: number) => void;
  confirm: (message: string, action: string, hint?: string) => boolean | Promise<boolean>;
  /** Logs a solo, as the S button does. */
  noteSolo: () => void;
  /** Colours every track by its type, in one undo step. */
  colorAll?: () => void;
  /** Freezes (true) or unfreezes (false) the track through the studio, which renders it. */
  freeze?: (on: boolean) => void;
  /** Asks for the track's delay in milliseconds. */
  delay?: () => void;
  /** Saves the track as a track preset (with its clips: a track template). */
  savePreset?: (keepClips: boolean) => void;
  /** The saved track presets, to add one as a new track below this one. */
  presets?: readonly string[];
  addPreset?: (name: string) => void;
}

export interface LaneMenuDeps {
  /** An empty clip there (instrument tracks only). */
  newClip?: () => void;
  /** Pastes what was copied there; absent while nothing was. */
  paste?: () => void;
  play: () => void;
  addMarker: () => void;
  /** Selects the track's clips; absent when it has none. */
  selectAll?: () => void;
}

/** The menu of an empty place on a track: what can go there. */
export const laneMenu = (d: LaneMenuDeps): MenuEntry[] =>
  tidyEntries([
    d.newClip && { label: "New clip here", keys: "dbl-click", run: d.newClip },
    { label: "Paste here", disabled: !d.paste, run: d.paste },
    SEPARATOR,
    { label: "Play from here", run: d.play },
    { label: "Add a marker here…", run: d.addMarker },
    SEPARATOR,
    { label: "Select this track's clips", disabled: !d.selectAll, run: d.selectAll },
  ]);

/** Tracks that can be frozen: those that make their own sound. */
export const canFreeze = (track: Track) => track.kind === "instrument" || track.kind === "audio";

export function trackMenu(track: Track, index: number, count: number, d: TrackMenuDeps): MenuEntry[] {
  const id = track.id;
  return tidyEntries([
    { label: "Rename", keys: "F2", run: d.rename },
    d.duplicate && { label: "Duplicate track", keys: d.duplicateKeys, run: d.duplicate },
    track.instrument && { label: "Open instrument", run: () => d.openDevice(track.instrument!.id) },
    SEPARATOR,
    { label: "Mute", checked: track.mute, run: () => d.run({ type: "set_track_mute", track: id, mute: !track.mute }) },
    {
      label: "Solo",
      checked: track.solo,
      run: () => {
        d.run({ type: "set_track_solo", track: id, solo: !track.solo });
        if (!track.solo) d.noteSolo();
      },
    },
    (track.kind === "instrument" || track.kind === "audio") && { label: "Record arm", checked: track.armed, run: () => d.run({ type: "set_track_armed", track: id, armed: !track.armed }) },
    d.freeze &&
      canFreeze(track) &&
      (track.frozen
        ? { label: "Unfreeze", run: () => d.freeze!(false) }
        : { label: "Freeze (render to audio)", run: () => d.freeze!(true) }),
    d.delay && { label: "Delay…", keys: track.bus.delay_ms ? formatDelay(track.bus.delay_ms) : undefined, run: d.delay },
    SEPARATOR,
    d.colorAll && { label: "Colour all tracks by type", run: d.colorAll },
    SEPARATOR,
    d.savePreset && track.kind !== "group" && { label: "Save as track preset…", run: () => d.savePreset!(false) },
    d.savePreset && track.kind !== "group" && { label: "Save as track template (with clips)…", run: () => d.savePreset!(true) },
    d.addPreset && {
      label: "Add track from preset",
      disabled: !d.presets?.length,
      items: (d.presets ?? []).map((name) => ({ label: name, run: () => d.addPreset!(name) })),
    },
    SEPARATOR,
    { label: d.across ? "Move left" : "Move up", disabled: index <= 0, run: () => d.run({ type: "move_track", track: id, index: index - 1 }) },
    { label: d.across ? "Move right" : "Move down", disabled: index >= count - 1, run: () => d.run({ type: "move_track", track: id, index: index + 1 }) },
    SEPARATOR,
    {
      label: track.kind === "group" ? "Delete group…" : "Delete track…",
      danger: true,
      run: async () => {
        const { text, hint } = deleteTrackAsk(track);
        if (await d.confirm(text, "Delete", hint)) d.run({ type: "remove_track", track: id });
      },
    },
  ]);
}

/** Most copies "Duplicate N times" makes in one go. */
const MAX_COPIES = 64;

/** One join for each track that has two or more of `clips` of one kind; none when no track does. */
export function joinCommands(clips: readonly Clip[]): { type: "join_clips"; clips: number[] }[] {
  const tracks = [...new Set(clips.map((c) => c.track))].map((t) => clips.filter((c) => c.track === t));
  return tracks
    .filter((on) => on.length > 1 && on.every((c) => c.content.type === on[0].content.type))
    .map((on) => ({ type: "join_clips" as const, clips: [...on].sort((a, b) => a.start - b.start).map((c) => c.id) }));
}

/** Note transforms for every target MIDI clip, all in one undo step. */
function noteItems(midi: Clip[], d: ClipMenuDeps): MenuEntry[] {
  const all = (transform: Record<string, unknown>) => () =>
    d.run(...midi.map((c): Command => ({ type: "transform_notes", clip: c.id, notes: [], transform })));
  return [
    { label: "Octave up", run: all({ op: "transpose", semitones: 12 }) },
    { label: "Octave down", run: all({ op: "transpose", semitones: -12 }) },
    SEPARATOR,
    { label: "Quantise to 1/16", run: all({ op: "quantize", grid: 0.25, strength: 1, ends: false }) },
    { label: "Legato", run: all({ op: "legato" }) },
    { label: "Reverse", run: all({ op: "reverse" }) },
    SEPARATOR,
    { label: "Double speed", run: all({ op: "stretch", factor: 0.5 }) },
    { label: "Half speed", run: all({ op: "stretch", factor: 2 }) },
    { label: "Softer (velocity −10%)", run: all({ op: "scale_velocity", factor: 0.9, offset: 0 }) },
    { label: "Louder (velocity +10%)", run: all({ op: "scale_velocity", factor: 1.1, offset: 0 }) },
  ];
}

/**
 * Fade curves and clip processing for every target audio clip, all in one undo step. Checks and
 * toggles follow `clip` (the one right-clicked) when it is audio, else the first audio target.
 */
export function audioItems(clip: Clip, audio: Clip[], d: Pick<ClipMenuDeps, "run">): MenuEntry[] {
  const ref = clip.content.type === "audio" ? clip : audio[0];
  if (!ref || ref.content.type !== "audio") return [];
  const props = ref.content.props ?? DEFAULT_PROPS;
  const all = (change: PropsChange) => () => d.run(...audio.map((c) => propsCommand(c.id, change)));
  const curves = (edge: "in" | "out") =>
    FADE_CURVES.map((c) => ({
      label: c.label,
      checked: (edge === "in" ? props.fade_in_curve : props.fade_out_curve) === c.value,
      run: all(edge === "in" ? { fade_in_curve: c.value } : { fade_out_curve: c.value }),
    }));
  return [
    { label: "Fade in curve", items: curves("in") },
    { label: "Fade out curve", items: curves("out") },
    { label: "Reverse", checked: props.reversed, run: all({ reversed: !props.reversed }) },
    { label: "Normalise", checked: props.normalize, run: all({ normalize: !props.normalize }) },
    { label: "Remove DC offset", checked: props.remove_dc, run: all({ remove_dc: !props.remove_dc }) },
  ];
}

export interface ClipMenuDeps {
  run: (...cmds: Command[]) => void;
  /** Opens a MIDI clip in the piano roll. */
  open: (clip: number) => void;
  ask: Ask;
  /** Splits the selection at the playhead (the playlist's Ctrl+E). */
  split: () => void;
  /** Copies the menu's clips to the playlist's clipboard. */
  copy: () => void;
  /** Copies them, then deletes them. */
  cut: () => void;
  /** Looks for the file of an audio clip whose file is missing; absent when none is. */
  findFile?: () => void;
  /** Deletes clips the playlist's way (closing the gaps in ripple mode); default: remove them. */
  remove?: (ids: number[]) => void;
  /** The project's next id, so "Duplicate linked" can link the copy it makes in the same batch. */
  nextId?: number;
  /** Selects clips (for "Select linked copies"), and every clip of the project to find them in. */
  selectClips?: (ids: number[]) => void;
  allClips?: readonly Clip[];
  /** Runs a server-side audio tool (slicing, consolidate, bounce); without it those items are left out. */
  audioTool?: RunAudioTool;
  /** The project's tempo, for the audio tools' millisecond fades (default 120). */
  bpm?: number;
}

/**
 * Trims the start (or the end) of each target that the playhead lies inside to the playhead:
 * one batch, so one undo step. Targets the playhead is outside of are left alone.
 */
function trimToPlayhead(targets: Clip[], playhead: number, run: (...cmds: Command[]) => void): MenuEntry {
  const inside = targets.filter((c) => canSplit(c, playhead));
  const at = roundBeats(playhead);
  return {
    label: "Trim to playhead",
    items: [
      {
        label: "Trim start to playhead",
        disabled: inside.length === 0,
        run: () => run(...inside.map((c): Command => ({ type: "trim_clip_start", clip: c.id, start: at }))),
      },
      {
        label: "Trim end to playhead",
        disabled: inside.length === 0,
        run: () => run(...inside.map((c): Command => ({ type: "resize_clip", clip: c.id, length: roundBeats(at - c.start) }))),
      },
    ],
  };
}

/**
 * The menu for right-clicking `clip`; `targets` are the clips it acts on (the selection when
 * the clip is in it, else just the clip). `playhead` and `bar` (beats) place split and duplicate.
 */
export function clipMenu(clip: Clip, targets: Clip[], playhead: number, bar: number, d: ClipMenuDeps): MenuEntry[] {
  const many = targets.length > 1;
  const start = Math.min(...targets.map((c) => c.start));
  const end = Math.max(...targets.map((c) => c.start + c.length));
  const span = snapTo(end - start, bar, "ceil") || bar;
  const midi = targets.filter((c) => c.content.type === "midi");
  const audio = targets.filter((c) => c.content.type === "audio");
  return tidyEntries([
    clip.content.type === "midi" && { label: "Open in piano roll", keys: "dbl-click", run: () => d.open(clip.id) },
    {
      label: "Rename…",
      keys: "F2",
      disabled: many,
      run: async () => {
        const name = (await d.ask("Clip name", clip.name, "Rename"))?.trim();
        if (name && name !== clip.name) d.run({ type: "rename_clip", clip: clip.id, name });
      },
    },
    SEPARATOR,
    { label: "Cut", keys: "Ctrl+X", run: d.cut },
    { label: "Copy", keys: "Ctrl+C", run: d.copy },
    {
      label: many ? `Duplicate ${targets.length} clips` : "Duplicate",
      keys: "Ctrl+D",
      run: () => d.run(...targets.map((c): Command => ({ type: "duplicate_clip", clip: c.id, start: c.start + span }))),
    },
    { label: "Split at playhead", keys: "Ctrl+E", disabled: !targets.some((c) => canSplit(c, playhead)), run: d.split },
    trimToPlayhead(targets, playhead, d.run),
    {
      label: "Duplicate N times…",
      run: async () => {
        const n = Number(await d.ask("How many copies?", "4", "Duplicate"));
        if (!Number.isInteger(n) || n < 1 || n > MAX_COPIES) return;
        const copies = Array.from({ length: n }, (_, i) =>
          targets.map((c): Command => ({ type: "duplicate_clip", clip: c.id, start: c.start + span * (i + 1) })),
        );
        d.run(...copies.flat());
      },
    },
    ...linkItems(clip, targets, span, d.nextId, d.run, d.ask, d.selectClips, d.allClips),
    many && {
      label: `Join ${targets.length} clips`,
      keys: "Ctrl+J",
      disabled: !joinCommands(targets).length,
      run: () => d.run(...joinCommands(targets)),
    },
    midi.length > 0 && { label: "Notes", items: noteItems(midi, d) },
    SEPARATOR,
    d.findFile && { label: "Find missing file…", run: d.findFile },
    d.findFile && SEPARATOR,
    ...audioItems(clip, audio, d),
    ...(d.audioTool ? audioToolItems(clip, targets, d.audioTool, d.bpm) : []),
    SEPARATOR,
    {
      label: many ? `Delete ${targets.length} clips` : "Delete",
      keys: "Del",
      danger: true,
      run: () =>
        d.remove ? d.remove(targets.map((c) => c.id)) : d.run(...targets.map((c): Command => ({ type: "remove_clip", clip: c.id }))),
    },
  ]);
}
