import { afterEach, describe, expect, it } from "vitest";
import { closeContextMenu, openContextMenu, placeMenu, SEPARATOR, stepIndex, tidyEntries, useContextMenu, type MenuEntry } from "./menu";

const entries: MenuEntry[] = [
  { label: "A", disabled: true },
  { label: "B" },
  SEPARATOR,
  { label: "C" },
  { label: "D", disabled: true },
];

describe("stepIndex", () => {
  it("skips separators and disabled items, wrapping", () => {
    expect(stepIndex(entries, -1, 1)).toBe(1);
    expect(stepIndex(entries, 1, 1)).toBe(3);
    expect(stepIndex(entries, 3, 1)).toBe(1);
    expect(stepIndex(entries, 1, -1)).toBe(3);
    expect(stepIndex(entries, 0, -1)).toBe(3);
  });
  it("finds nothing in a menu of disabled items", () => {
    expect(stepIndex([{ label: "x", disabled: true }, SEPARATOR], -1, 1)).toBe(-1);
  });
});

describe("placeMenu", () => {
  it("opens at the point when it fits", () => {
    expect(placeMenu(100, 100, 200, 150, 1000, 800)).toEqual({ left: 100, top: 100 });
  });
  it("flips left and up near the right and bottom edges", () => {
    expect(placeMenu(900, 700, 200, 150, 1000, 800)).toEqual({ left: 700, top: 550 });
    // A submenu flips to the other side of its parent.
    expect(placeMenu(900, 100, 200, 150, 1000, 800, 700)).toEqual({ left: 500, top: 100 });
  });
  it("stays inside a viewport smaller than the menu would need either way", () => {
    expect(placeMenu(50, 50, 200, 300, 220, 200)).toEqual({ left: 4, top: 4 });
  });
});

describe("tidyEntries", () => {
  it("drops left-out items and stray separators", () => {
    expect(tidyEntries([SEPARATOR, { label: "a" }, false, SEPARATOR, null, SEPARATOR, { label: "b" }, SEPARATOR])).toEqual([
      { label: "a" },
      SEPARATOR,
      { label: "b" },
    ]);
  });
});

describe("store", () => {
  afterEach(closeContextMenu);
  it("opens and closes, ignoring a menu with no items", () => {
    openContextMenu(1, 2, [SEPARATOR]);
    expect(useContextMenu.getState().menu).toBeNull();
    openContextMenu(1, 2, [{ label: "x" }]);
    expect(useContextMenu.getState().menu).toMatchObject({ x: 1, y: 2 });
    closeContextMenu();
    expect(useContextMenu.getState().menu).toBeNull();
  });
});
