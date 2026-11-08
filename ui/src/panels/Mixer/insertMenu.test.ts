import { describe, expect, it, vi } from "vitest";
import type { Device } from "../../api/types";
import { isItem, type MenuItem } from "../../overlays/ContextMenu/menu";
import { insertMenu } from "./insertMenu";

const delay = { id: 7, kind: "fx.delay", name: "Delay", params: {}, data: {}, bypass: false } as unknown as Device;

describe("mixer insert menu", () => {
  it("opens, moves along the strip and removes only when asked", () => {
    const run = vi.fn();
    const open = vi.fn();
    const items = insertMenu(delay, undefined, 0, 2, run, open).filter(isItem) as MenuItem[];
    const labels = items.map((i) => i.label);
    expect(labels[0]).toBe("Open in the rack");
    expect(labels).toContain("Move down");
    expect(items.find((i) => i.label === "Move up")!.disabled).toBe(true);
    expect(run).not.toHaveBeenCalled();
    items.find((i) => i.label === "Remove effect")!.run!();
    expect(run).toHaveBeenCalledWith({ type: "remove_device", device: 7 });
    items[0].run!();
    expect(open).toHaveBeenCalled();
  });
});
