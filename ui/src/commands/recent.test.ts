import { describe, expect, it } from "vitest";
import { pushRecent, withRecentFirst } from "./recent";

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
});
