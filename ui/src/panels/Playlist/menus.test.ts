import { describe, expect, it, vi } from "vitest";
import type { Clip, Command, Track } from "../../api/types";
import { isItem, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { clipMenu, trackMenu } from "./menus";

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
  it("moves within the list and deletes only once confirmed", () => {
    const d = deps();
    const menu = trackMenu(track, 0, 2, d);
    expect(item(menu, "Move up").disabled).toBe(true);
    item(menu, "Move down").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "move_track", track: 3, index: 1 });
    d.confirm.mockReturnValueOnce(false);
    item(menu, "Delete").run!();
    expect(d.run).toHaveBeenCalledTimes(1);
    item(menu, "Delete").run!();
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

  it("duplicates and deletes every target in one batch", () => {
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
    expect(item(menu, "Rename").disabled).toBe(true);
    expect(item(menu, "Split").disabled).toBe(true);
  });
  it("renames one clip and splits when the playhead is inside it", () => {
    const d = deps();
    const a = clip(1, 0, 4);
    const menu = clipMenu(a, [a], 2, 4, d);
    item(menu, "Rename").run!();
    expect(d.run).toHaveBeenLastCalledWith({ type: "rename_clip", clip: 1, name: "New" });
    expect(item(menu, "Split").disabled).toBe(false);
    item(menu, "Open in piano roll").run!();
    expect(d.open).toHaveBeenCalledWith(1);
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
  it("duplicates N times and joins clips on one track", () => {
    const d = { ...deps(), ask: vi.fn(() => "2") };
    const a = clip(1, 0, 4);
    const b = clip(2, 4, 4);
    const menu = clipMenu(a, [a, b], 0, 4, d);
    item(menu, "Duplicate N times").run!();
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
});
