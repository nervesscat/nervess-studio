import { describe, expect, it } from "vitest";
import type { Clip } from "../../api/types";
import { rippleDelete, rippleResize } from "./ripple";

const clip = (id: number, track: number, start: number, length: number): Clip => ({
  id,
  track,
  name: `c${id}`,
  start,
  length,
  content: { type: "midi", notes: [] },
});

// Track 1: 0..4, 4..8, 8..12; track 2: 4..8 (never moves with track 1).
const song = [clip(1, 1, 0, 4), clip(2, 1, 4, 4), clip(3, 1, 8, 4), clip(4, 2, 4, 4)];

describe("ripple", () => {
  it("closes the gap a deleted clip leaves on its own track", () => {
    expect(rippleDelete(song, [2])).toEqual([
      { type: "remove_clip", clip: 2 },
      { type: "move_clip", clip: 3, start: 4, track: null },
    ]);
  });

  it("closes only time no other clip still covers, and sums gaps", () => {
    const layered = [...song, clip(5, 1, 5, 2)];
    // Deleting 2 leaves 5 covering 5..7: the gaps are 4..5 and 7..8, two beats in all.
    expect(rippleDelete(layered, [2])).toContainEqual({ type: "move_clip", clip: 3, start: 6, track: null });
    expect(rippleDelete(layered, [2])).toContainEqual({ type: "move_clip", clip: 5, start: 4, track: null });
    // Two deleted clips: the last one moves back by both.
    expect(rippleDelete(song, [1, 2])).toContainEqual({ type: "move_clip", clip: 3, start: 0, track: null });
  });

  it("pushes and pulls what follows a resized clip", () => {
    expect(rippleResize(song, new Map([[1, 6]]))).toEqual([
      { type: "resize_clip", clip: 1, length: 6 },
      { type: "move_clip", clip: 2, start: 6, track: null },
      { type: "move_clip", clip: 3, start: 10, track: null },
    ]);
    expect(rippleResize(song, new Map([[2, 2]]))).toEqual([
      { type: "resize_clip", clip: 2, length: 2 },
      { type: "move_clip", clip: 3, start: 6, track: null },
    ]);
    expect(rippleResize(song, new Map([[2, 4]]))).toEqual([]);
  });
});
