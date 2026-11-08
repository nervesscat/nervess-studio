import { describe, expect, it, vi } from "vitest";
import { isItem, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { noteMenu, type NoteActions } from "./menus";

const item = (menu: MenuEntry[], label: string) => menu.filter(isItem).find((i) => i.label.startsWith(label)) as MenuItem;
const actions = (): NoteActions => ({
  remove: vi.fn(),
  duplicate: vi.fn(),
  copy: vi.fn(),
  cut: vi.fn(),
  paste: vi.fn(),
  selectAll: vi.fn(),
  transpose: vi.fn(),
  quantise: vi.fn(),
  dialog: vi.fn(),
  apply: vi.fn(),
  velocity: vi.fn(),
  mute: vi.fn(),
});

describe("noteMenu", () => {
  it("runs the editor's actions, read when picked", () => {
    let a = actions();
    const menu = noteMenu(3, false, () => a);
    a = actions(); // the selection changed after the menu opened
    item(menu, "Octave down").run!();
    item(menu, "Delete 3 notes").run!();
    item(menu, "Quantise…").run!();
    item(menu, "Humanise…").run!();
    item(menu, "Mute / Unmute").run!();
    item(menu, "Velocity").items!.filter(isItem)[1].run!();
    item(menu, "Functions").items!.filter(isItem).find((i) => i.label === "Legato")!.run!();
    expect(a.transpose).toHaveBeenCalledWith(-12);
    expect(a.remove).toHaveBeenCalled();
    expect(a.velocity).toHaveBeenCalledWith(0.5);
    expect(a.apply).toHaveBeenCalledWith("Legato");
    expect(a.dialog).toHaveBeenCalledWith("quantize");
    expect(a.dialog).toHaveBeenCalledWith("humanize");
    expect(a.mute).toHaveBeenCalled();
    expect(item(menu, "Paste").disabled).toBe(true);
    const transform = vi.fn();
    a = { ...actions(), transform };
    const groove = item(menu, "Transform clip").items!.filter(isItem).find((i) => i.label === "Groove")!;
    groove.items!.filter(isItem)[0].run!();
    expect(transform).toHaveBeenCalledWith(expect.objectContaining({ tool: "apply_groove" }));
  });
  it("offers only whole-clip items on the empty grid", () => {
    const menu = noteMenu(0, true, actions);
    expect(item(menu, "Delete")).toBeUndefined();
    expect(item(menu, "Select all")).toBeDefined();
    expect(item(menu, "Paste").disabled).toBe(false);
  });
});
