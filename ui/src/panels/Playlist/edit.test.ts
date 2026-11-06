import { describe, expect, it } from "vitest";
import type { Clip } from "../../api/types";
import { canSplit, splitPlan } from "./edit";

const clip: Clip = {
  id: 7,
  track: 1,
  name: "Bass",
  start: 4,
  length: 8,
  content: {
    type: "midi",
    notes: [
      { id: 1, pitch: 40, start: 0, length: 1, velocity: 0.8 },
      { id: 2, pitch: 42, start: 1.5, length: 2, velocity: 0.7 },
      { id: 3, pitch: 43, start: 4, length: 1, velocity: 0.9 },
    ],
  },
};

describe("split", () => {
  it("only splits inside the clip", () => {
    expect(canSplit(clip, 6)).toBe(true);
    expect(canSplit(clip, 4)).toBe(false);
    expect(canSplit(clip, 12)).toBe(false);
  });
  it("duplicates at the cut, then trims both halves and their notes", () => {
    const p = splitPlan(clip, 7);
    expect(p.first).toEqual({ type: "duplicate_clip", clip: 7, start: 7 });
    const [l, r, ln, rn] = p.second(99);
    expect(l).toEqual({ type: "resize_clip", clip: 7, length: 3 });
    expect(r).toEqual({ type: "resize_clip", clip: 99, length: 5 });
    expect(ln).toMatchObject({ clip: 7, notes: [{ pitch: 40, length: 1 }, { pitch: 42, start: 1.5, length: 1.5 }] });
    expect(rn).toMatchObject({ clip: 99, notes: [{ pitch: 43, start: 1 }] });
  });
});
