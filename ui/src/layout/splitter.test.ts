import { describe, expect, it } from "vitest";
import { KEY_STEP, KEY_STEP_BIG, keyDelta } from "./Splitter";

describe("splitter keys", () => {
  it("move along their own axis only", () => {
    expect(keyDelta("x", "ArrowRight", false)).toBe(KEY_STEP);
    expect(keyDelta("x", "ArrowLeft", true)).toBe(-KEY_STEP_BIG);
    expect(keyDelta("x", "ArrowUp", false)).toBeNull();
    expect(keyDelta("y", "ArrowUp", false)).toBe(-KEY_STEP);
    expect(keyDelta("y", "ArrowDown", true)).toBe(KEY_STEP_BIG);
    expect(keyDelta("y", "a", false)).toBeNull();
  });
});
