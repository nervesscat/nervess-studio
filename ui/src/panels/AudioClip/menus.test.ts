import { describe, expect, it, vi } from "vitest";
import { isItem, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { clipMenu, fadeMenu } from "./menus";

const item = (menu: MenuEntry[], label: string) => menu.filter(isItem).find((i) => i.label.startsWith(label)) as MenuItem;

describe("audio clip menus", () => {
  it("picks a fade curve, the current one checked", () => {
    const set = vi.fn();
    const menu = fadeMenu("out", "s_curve", true, set, vi.fn());
    expect(item(menu, "Fade out: S-curve").checked).toBe(true);
    item(menu, "Fade out: Equal").run!();
    expect(set).toHaveBeenCalledWith("equal_power");
    expect(item(fadeMenu("in", "linear", false, set, vi.fn()), "Remove fade in").disabled).toBe(true);
  });

  it("toggles props and offers point deletion only on a point", () => {
    const act = { reverse: vi.fn(), normalize: vi.fn(), removeDc: vi.fn(), resetGain: vi.fn(), removePoint: vi.fn(), clearEnvelope: vi.fn(), split: vi.fn() };
    const state = { reversed: true, normalize: false, removeDc: false, points: 0, onPoint: false, canSplit: false };
    const menu = clipMenu(state, act);
    expect(item(menu, "Delete point")).toBeUndefined();
    item(menu, "Reverse").run!();
    expect(act.reverse).toHaveBeenCalledWith(false);
    expect(item(menu, "Split at playhead").disabled).toBe(true);
    expect(item(clipMenu({ ...state, onPoint: true, points: 1 }, act), "Delete point")).toBeDefined();
  });
});
