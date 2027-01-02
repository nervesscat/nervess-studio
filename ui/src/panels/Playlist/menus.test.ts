import { describe, expect, it, vi } from "vitest";
import type { Clip, Command, Track } from "../../api/types";
import { isItem, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { clipMenu, joinCommands, laneMenu, trackMenu } from "./menus";

const item = (menu: MenuEntry[], label: string) => menu.filter(isItem).find((i) => i.label.startsWith(label)) as MenuItem;

const track: Track = {
  id: 3,
  name: "Lead",
  kind: "instrument",
  color: "#fff",
  instrument: null,
  bus: { volume_db: 0, pan: 0, effects: [] } as unknown as Track["bus"],
  mute: false,
  solo: true,
  armed: false,
};

const clip = (id: number, start: number, length: number): Clip => ({ id, track: 1, name: `c${id}`, start, length, content: { type: "midi", notes: [] } });

describe("laneMenu", () => {
  it("offers a clip only where one can go, and what was copied once something was", () => {
    const d = { newClip: vi.fn(), paste: vi.fn(), play: vi.fn(), addMarker: vi.fn(), selectAll: vi.fn() };
    const menu = laneMenu(d);
    item(menu, "New clip").run!();
    item(menu, "Paste").run!();
    expect([d.newClip.mock.calls.length, d.paste.mock.calls.length]).toEqual([1, 1]);
    const audio = laneMenu({ ...d, newClip: undefined, paste: undefined });
    expect(item(audio, "New clip")).toBeUndefined();
    expect(item(audio, "Paste").disabled).toBe(true);
  });
});

describe("trackMenu", () => {
  const deps = () => ({ run: vi.fn<(...c: Command[]) => void>(), rename: vi.fn(), openDevice: vi.fn(), confirm: vi.fn(() => true), noteSolo: vi.fn() });

  it("toggles mute and solo with their commands", () => {
    const d = deps();
    const menu = trackMenu(track, 0, 2, d);
    item(menu, "Mute").run!();
    item(menu, "Solo").run!();
    expect(d.run.mock.calls).toEqual([[{ type: "set_track_mute", track: 3, mute: true }], [{ type: "set_track_solo", track: 3, solo: false }]]);
    expect(item(menu, "Solo").checked).toBe(true);
    expect(d.noteSolo).not.toHaveBeenCalled();
  });
  it("moves within the list and deletes only once confirmed", async () => {
    const d = deps();
    const menu = trackMenu(track, 0, 2, d);
    expect(item(menu, "Move up").disabled).toBe(true);
    item(menu, "Move down").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "move_track", track: 3, index: 1 });
    d.confirm.mockReturnValueOnce(false);
    await item(menu, "Delete").run!();
    expect(d.run).toHaveBeenCalledTimes(1);
    await item(menu, "Delete").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "remove_track", track: 3 });
  });
  it("freezes and unfreezes through the studio, for tracks that make sound", () => {
    const freeze = vi.fn();
    const d = { ...deps(), freeze };
    item(trackMenu(track, 0, 1, d), "Freeze").run!();
    expect(freeze).toHaveBeenLastCalledWith(true);
    const frozen = { ...track, frozen: "frozen/song-lead-3-r4.wav" };
    expect(item(trackMenu(frozen, 0, 1, d), "Freeze")).toBeUndefined();
    item(trackMenu(frozen, 0, 1, d), "Unfreeze").run!();
    expect(freeze).toHaveBeenLastCalledWith(false);
    expect(d.run).not.toHaveBeenCalled();
    expect(item(trackMenu({ ...track, kind: "group" }, 0, 1, d), "Freeze")).toBeUndefined();
    expect(item(trackMenu(track, 0, 1, deps()), "Freeze")).toBeUndefined();
  });
  it("offers the instrument only when there is one", () => {
    expect(item(trackMenu(track, 0, 1, deps()), "Open instrument")).toBeUndefined();
  });
});

describe("clipMenu", () => {
  const deps = () => ({ run: vi.fn<(...c: Command[]) => void>(), open: vi.fn(), ask: vi.fn(() => "New"), split: vi.fn(), copy: vi.fn(), cut: vi.fn() });

  it("duplicates, names and deletes every target in one batch", async () => {
    const d = deps();
    const a = clip(1, 0, 4);
    const b = clip(2, 4, 2);
    const menu = clipMenu(a, [a, b], 100, 4, d);
    item(menu, "Duplicate").run!();
    expect(d.run).toHaveBeenLastCalledWith(
      { type: "duplicate_clip", clip: 1, start: 8 },
      { type: "duplicate_clip", clip: 2, start: 12 },
    );
    item(menu, "Delete").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "remove_clip", clip: 1 }, { type: "remove_clip", clip: 2 });
    await item(menu, "Rename 2 clips").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "rename_clip", clip: 1, name: "New" }, { type: "rename_clip", clip: 2, name: "New" });
    expect(item(menu, "Split").disabled).toBe(true);
  });
  it("renames one clip and splits when the playhead is inside it", async () => {
    const d = deps();
    const a = clip(1, 0, 4);
    const menu = clipMenu(a, [a], 2, 4, d);
    await item(menu, "Rename").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "rename_clip", clip: 1, name: "New" });
    expect(item(menu, "Split").disabled).toBe(false);
    item(menu, "Open in piano roll").run!();
    expect(d.open).toHaveBeenCalledWith(1);
  });
  it("trims the start or the end of each clip the playhead is inside", () => {
    const d = deps();
    const a = clip(1, 0, 8);
    const b = clip(2, 10, 4);
    const menu = clipMenu(a, [a, b], 3, 4, d);
    const sub = (name: string) => item(menu, "Trim to playhead").items!.filter(isItem).find((i) => i.label === name)!;
    expect(sub("Trim start to playhead").disabled).toBe(false);
    sub("Trim start to playhead").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "trim_clip_start", clip: 1, start: 3 });
    sub("Trim end to playhead").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "resize_clip", clip: 1, length: 3 });
  });
  it("disables the trims when the playhead is outside every target", () => {
    const d = deps();
    const a = clip(1, 0, 4);
    const menu = clipMenu(a, [a], 9, 4, d);
    const sub = item(menu, "Trim to playhead").items!.filter(isItem);
    expect(sub.every((i) => i.disabled)).toBe(true);
  });
  it("cuts and copies through the playlist's clipboard", () => {
    const d = deps();
    const a = clip(1, 0, 4);
    const menu = clipMenu(a, [a], 2, 4, d);
    item(menu, "Cut").run!();
    item(menu, "Copy").run!();
    expect(d.cut).toHaveBeenCalledTimes(1);
    expect(d.copy).toHaveBeenCalledTimes(1);
  });
  it("duplicates N times and joins clips on one track", async () => {
    const d = { ...deps(), ask: vi.fn(() => "2") };
    const a = clip(1, 0, 4);
    const b = clip(2, 4, 4);
    const menu = clipMenu(a, [a, b], 0, 4, d);
    await item(menu, "Duplicate N times").run!();
    expect(d.run).toHaveBeenLastCalledWith(
      { type: "duplicate_clip", clip: 1, start: 8 },
      { type: "duplicate_clip", clip: 2, start: 12 },
      { type: "duplicate_clip", clip: 1, start: 16 },
      { type: "duplicate_clip", clip: 2, start: 20 },
    );
    item(menu, "Join").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "join_clips", clips: [1, 2] });
    expect(item(clipMenu(a, [a], 0, 4, d), "Join")).toBeUndefined();
  });
  it("joins track by track, the earliest clip first", () => {
    const on = (id: number, start: number, track: number) => ({ ...clip(id, start, 4), track });
    expect(joinCommands([on(1, 8, 1), on(2, 0, 1), on(3, 0, 2), on(4, 4, 3), on(5, 0, 3)])).toEqual([
      { type: "join_clips", clips: [2, 1] },
      { type: "join_clips", clips: [5, 4] },
    ]);
    expect(joinCommands([on(1, 0, 1), on(3, 0, 2)])).toEqual([]);
  });
  it("transforms the notes of every MIDI target", () => {
    const d = deps();
    const a = clip(1, 0, 4);
    const notes = item(clipMenu(a, [a], 0, 4, d), "Notes").items!;
    item(notes, "Octave up").run!();
    expect(d.run).toHaveBeenLastCalledWith({
      type: "transform_notes",
      clip: 1,
      notes: [],
      transform: { op: "transpose", semitones: 12 },
    });
  });
  it("offers fade curves, reverse, normalise and remove DC for audio clips only", () => {
    const d = deps();
    const a: Clip = {
      id: 5,
      track: 1,
      name: "vox",
      start: 0,
      length: 4,
      content: { type: "audio", source: "v.wav", offset_seconds: 0, gain_db: 0, fade_in_beats: 0, fade_out_beats: 0 },
    };
    const b: Clip = { ...a, id: 6, start: 4 };
    const m = clip(1, 0, 4);
    const menu = clipMenu(a, [a, b, m], 0, 4, d);
    const fadeIn = item(menu, "Fade in curve").items!;
    expect(item(fadeIn, "Linear").checked).toBe(true);
    item(fadeIn, "S-curve").run!();
    expect(d.run).toHaveBeenLastCalledWith(
      { type: "set_audio_clip_props", clip: 5, fade_in_curve: "s_curve" },
      { type: "set_audio_clip_props", clip: 6, fade_in_curve: "s_curve" },
    );
    item(item(menu, "Fade out curve").items!, "Equal power").run!();
    expect(d.run).toHaveBeenLastCalledWith(
      { type: "set_audio_clip_props", clip: 5, fade_out_curve: "equal_power" },
      { type: "set_audio_clip_props", clip: 6, fade_out_curve: "equal_power" },
    );
    item(menu, "Reverse").run!();
    expect(d.run).toHaveBeenLastCalledWith(
      { type: "set_audio_clip_props", clip: 5, reversed: true },
      { type: "set_audio_clip_props", clip: 6, reversed: true },
    );
    item(menu, "Normalise").run!();
    item(menu, "Remove DC").run!();
    expect(d.run).toHaveBeenLastCalledWith(
      { type: "set_audio_clip_props", clip: 5, remove_dc: true },
      { type: "set_audio_clip_props", clip: 6, remove_dc: true },
    );
    const midiMenu = clipMenu(m, [m], 0, 4, d);
    for (const label of ["Fade in curve", "Fade out curve", "Reverse", "Normalise", "Remove DC"]) expect(item(midiMenu, label)).toBeUndefined();
  });
});
