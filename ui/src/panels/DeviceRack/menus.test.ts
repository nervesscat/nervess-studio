import { describe, expect, it, vi } from "vitest";
import type { Command, Device, DeviceInfo } from "../../api/types";
import { isItem, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { deviceMenu } from "./menus";

const item = (menu: MenuEntry[], label: string) => menu.filter(isItem).find((i) => i.label.startsWith(label)) as MenuItem;

const device = { id: 9, kind: "fx.test", name: "Test", params: { mix: 0.2 }, bypass: false } as unknown as Device;
const info = { kind: "fx.test", name: "Test", params: [{ id: "mix", name: "Mix", min: 0, max: 1, default: 0.5, unit: "normal", choices: [], group: "" }] } as unknown as DeviceInfo;
const deps = () => ({ run: vi.fn<(...c: Command[]) => void>(), applyPreset: vi.fn(), moveTo: vi.fn() });
const ctx = { device, info, isEffect: true, index: 0, count: 2, presets: [{ name: "Wide", tags: [], params: { mix: 1 } }], current: "Wide" };

describe("deviceMenu", () => {
  it("bypasses, moves and removes with their commands", () => {
    const d = deps();
    const menu = deviceMenu(ctx, d);
    item(menu, "Bypass").run!();
    expect(item(menu, "Move left").disabled).toBe(true);
    item(menu, "Move right").run!();
    item(menu, "Remove effect").run!();
    expect(d.run.mock.calls).toEqual([
      [{ type: "set_bypass", device: 9, bypass: true }],
      [{ type: "move_effect", device: 9, index: 1 }],
      [{ type: "remove_device", device: 9 }],
    ]);
  });
  it("loads presets and resets to the defaults", () => {
    const d = deps();
    const menu = deviceMenu(ctx, d);
    const wide = item(menu, "Presets").items!.filter(isItem)[0];
    expect(wide.checked).toBe(true);
    wide.run!();
    expect(d.applyPreset).toHaveBeenCalledWith("Wide");
    item(menu, "Reset").run!();
    expect(d.moveTo).toHaveBeenCalledWith({ mix: 0.5 });
  });
  it("has no chain moves for an instrument", () => {
    const menu = deviceMenu({ ...ctx, isEffect: false, presets: [] }, deps());
    expect(item(menu, "Move left")).toBeUndefined();
    expect(item(menu, "Presets")).toBeUndefined();
    expect(item(menu, "Remove instrument")).toBeDefined();
  });
});
