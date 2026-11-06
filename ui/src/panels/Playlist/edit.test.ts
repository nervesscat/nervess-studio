import { describe, expect, it } from "vitest";
import type { Clip } from "../../api/types";
import { canSplit, splitCommand } from "./edit";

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
  it("is one split_clip at the cut, on the grid's rounding", () => {
    expect(splitCommand(clip, 7)).toEqual({ type: "split_clip", clip: 7, at: 7 });
    expect(splitCommand(clip, 7.0000000001)).toEqual({ type: "split_clip", clip: 7, at: 7 });
  });
});
