import { describe, expect, it } from "vitest";
import { KEYMAP } from "../shortcuts/keymap";
import { trackEntries } from "./paletteEntries";
import { pushRecent, USUAL, withRecentFirst, withUsualFirst } from "./recent";

describe("recent palette entries", () => {
  it("moves the used one to the front, once, capped", () => {
    expect(pushRecent(["a", "b", "c"], "b")).toEqual(["b", "a", "c"]);
    expect(pushRecent(["a", "b"], "c", 2)).toEqual(["c", "a"]);
  });
  it("puts recent entries that still exist first", () => {
    const items = ["x", "y", "z"].map((id) => ({ id }));
    expect(withRecentFirst(items, ["z", "gone", "x"]).map((i) => i.id)).toEqual(["z", "x", "y"]);
    expect(withRecentFirst(items, [])).toEqual(items);
  });
  it("starts with the usual entries while nothing was used", () => {
    const items = ["Tap tempo", "Delete clips", "Play / stop", "Save project"].map((label) => ({ id: label, label }));
    expect(withUsualFirst(items).map((i) => i.label)).toEqual(["Play / stop", "Save project", "Tap tempo", "Delete clips"]);
    expect(withRecentFirst(withUsualFirst(items), ["Delete clips"]).map((i) => i.label)).toEqual(["Delete clips", "Play / stop", "Save project", "Tap tempo"]);
  });
  it("names usual entries that exist", () => {
    const known = new Set([...KEYMAP.flatMap((t) => t.defs.map((k) => k.label)), ...trackEntries(null, null).map((e) => e.label)]);
    expect(USUAL.filter((l) => !known.has(l))).toEqual([]);
  });
});
