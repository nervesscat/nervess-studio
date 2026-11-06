// Context menus for the playlist's track headers and clips. Pure: every edit is a command
// handed to `run`; anything that is not an edit goes through the other callbacks.

import type { Clip, Command, Track } from "../../api/types";
import { SEPARATOR, tidyEntries, type MenuEntry } from "../../overlays/ContextMenu/menu";
import { snapTo } from "../../lib/time";
import { canSplit } from "./edit";

export interface TrackMenuDeps {
  run: (...cmds: Command[]) => void;
  /** Starts the header's inline rename. */
  rename: () => void;
  /** Copies the track below itself and selects the copy. */
  duplicate: () => void;
  /** Opens a device in the rack. */
  openDevice: (device: number) => void;
  confirm: (message: string) => boolean;
  /** Logs a solo, as the S button does. */
  noteSolo: () => void;
}

export function trackMenu(track: Track, index: number, count: number, d: TrackMenuDeps): MenuEntry[] {
  const id = track.id;
  return tidyEntries([
    { label: "Rename", keys: "dbl-click", run: d.rename },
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
    { label: "Record arm", checked: track.armed, run: () => d.run({ type: "set_track_armed", track: id, armed: !track.armed }) },
    SEPARATOR,
    { label: "Duplicate track", run: d.duplicate },
    { label: "Move up", disabled: index <= 0, run: () => d.run({ type: "move_track", track: id, index: index - 1 }) },
    { label: "Move down", disabled: index >= count - 1, run: () => d.run({ type: "move_track", track: id, index: index + 1 }) },
    SEPARATOR,
    {
      label: "Delete track",
      danger: true,
      run: () => {
        const ask = track.kind === "group" ? `Remove group "${track.name}"? Its tracks stay.` : `Remove track "${track.name}" and its clips?`;
        if (d.confirm(ask)) d.run({ type: "remove_track", track: id });
      },
    },
  ]);
}

export interface ClipMenuDeps {
  run: (...cmds: Command[]) => void;
  /** Opens a MIDI clip in the piano roll. */
  open: (clip: number) => void;
  ask: (label: string, value: string) => string | null;
  /** Splits the selection at the playhead (the playlist's Ctrl+E). */
  split: () => void;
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
  return tidyEntries([
    clip.content.type === "midi" && { label: "Open in piano roll", keys: "dbl-click", run: () => d.open(clip.id) },
    {
      label: "Rename…",
      keys: "F2",
      disabled: many,
      run: () => {
        const name = d.ask("Clip name", clip.name)?.trim();
        if (name && name !== clip.name) d.run({ type: "rename_clip", clip: clip.id, name });
      },
    },
    SEPARATOR,
    {
      label: many ? `Duplicate ${targets.length} clips` : "Duplicate",
      keys: "Ctrl+D",
      run: () => d.run(...targets.map((c): Command => ({ type: "duplicate_clip", clip: c.id, start: c.start + span }))),
    },
    { label: "Split at playhead", keys: "Ctrl+E", disabled: !targets.some((c) => canSplit(c, playhead)), run: d.split },
    SEPARATOR,
    {
      label: many ? `Delete ${targets.length} clips` : "Delete",
      keys: "Del",
      danger: true,
      run: () => d.run(...targets.map((c): Command => ({ type: "remove_clip", clip: c.id }))),
    },
  ]);
}
