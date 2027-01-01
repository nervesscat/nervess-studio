import { describe, expect, it, vi } from "vitest";
import type { Command, Track } from "../../api/types";
import { isItem, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { trackMenu } from "./menus";

const item = (menu: MenuEntry[], label: string) => menu.filter(isItem).find((i) => i.label.startsWith(label)) as MenuItem | undefined;

const track = (kind: Track["kind"]): Track =>
  ({ id: 3, name: "Bass", kind, color: "#fff", instrument: null, bus: { volume_db: 0, pan: 0, effects: [] }, mute: false, solo: false, armed: false }) as unknown as Track;

describe("what the track menu offers", () => {
  it("duplicates any track, and arms only those that can record", () => {
    const d = { run: vi.fn(), rename: vi.fn(), openDevice: vi.fn(), confirm: () => true, noteSolo: vi.fn(), duplicate: vi.fn() };
    item(trackMenu(track("audio"), 0, 1, d), "Duplicate track")!.run!();
    expect(d.duplicate).toHaveBeenCalled();
    expect(item(trackMenu(track("audio"), 0, 1, d), "Record arm")).toBeDefined();
    for (const kind of ["return", "group"] as const) expect(item(trackMenu(track(kind), 0, 1, d), "Record arm")).toBeUndefined();
  });
});

describe("track presets in the track menu", () => {
  const deps = () => ({
    run: vi.fn<(...c: Command[]) => void>(),
    rename: vi.fn(),
    openDevice: vi.fn(),
    confirm: vi.fn(() => true),
    noteSolo: vi.fn(),
    savePreset: vi.fn<(keep: boolean) => void>(),
    addPreset: vi.fn<(name: string) => void>(),
    presets: ["Dub Bass", "Vocal Bus"],
  });

  it("saves the track as a preset or a template, and adds one from the list", () => {
    const d = deps();
    const menu = trackMenu(track("instrument"), 0, 1, d);
    item(menu, "Save as track preset")!.run!();
    item(menu, "Save as track template")!.run!();
    expect(d.savePreset.mock.calls).toEqual([[false], [true]]);
    const add = item(menu, "Add track from preset")!;
    expect(add.items!.filter(isItem).map((i) => i.label)).toEqual(["Dub Bass", "Vocal Bus"]);
    (add.items![1] as MenuItem).run!();
    expect(d.addPreset).toHaveBeenCalledWith("Vocal Bus");
  });

  it("does not save a group, and greys out adding when nothing is saved", () => {
    const d = { ...deps(), presets: [] };
    const menu = trackMenu(track("group"), 0, 1, d);
    expect(item(menu, "Save as track preset")).toBeUndefined();
    expect(item(menu, "Add track from preset")!.disabled).toBe(true);
  });
});
