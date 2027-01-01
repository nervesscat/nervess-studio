import { describe, expect, it } from "vitest";
import type { Clip, CompSegment } from "../../api/types";
import { takeBadge } from "./draw";
import { currentComp, laneTakes, playingComp, swipe, swipeCommand, swipeSpan } from "./comp";

const content = { type: "midi" as const, notes: [] };
const seg = (take: number, start: number, end: number): CompSegment => ({ take, start, end });
const clip = (extra: Partial<Clip> = {}): Clip => ({
  id: 7,
  track: 1,
  name: "Riff",
  start: 8,
  length: 8,
  content,
  takes: [
    { id: 1, name: "Take 1", content },
    { id: 2, name: "Take 2", content },
    { id: 3, name: "Take 3", content },
  ],
  active_take: 2,
  ...extra,
});

describe("comp", () => {
  it("starts from the active take over the whole clip when there is no comp", () => {
    expect(currentComp(clip())).toEqual([seg(2, 0, 8)]);
    expect(currentComp(clip({ active_take: undefined }))).toEqual([seg(1, 0, 8)]);
    expect(swipe(currentComp(clip()), 3, 2, 4, 8)).toEqual([seg(2, 0, 2), seg(3, 2, 4), seg(2, 4, 8)]);
  });

  it("reads the comp take's segments and leaves the comp out of the lanes", () => {
    const c = clip({
      takes: [...clip().takes!, { id: 9, name: "Comp", content, comp: [seg(1, 0, 4), seg(3, 4, 8)] }],
      active_take: 9,
    });
    expect(currentComp(c)).toEqual([seg(1, 0, 4), seg(3, 4, 8)]);
    expect(laneTakes(c).map((t) => t.id)).toEqual([1, 2, 3]);
  });

  it("marks what plays: the comp, or the take picked after it, whole", () => {
    const c = clip({
      takes: [...clip().takes!, { id: 9, name: "Comp", content, comp: [seg(1, 0, 4), seg(3, 4, 8)] }],
      active_take: 9,
    });
    expect(playingComp(c)).toEqual([seg(1, 0, 4), seg(3, 4, 8)]);
    expect(playingComp({ ...c, active_take: 3 })).toEqual([seg(3, 0, 8)]);
    expect(takeBadge(c)).toBe("Comp");
    expect(takeBadge({ ...c, active_take: 3 })).toBe("3/3");
  });

  it("splits a segment when swiping into its middle", () => {
    expect(swipe([seg(1, 0, 8)], 2, 3, 5, 8)).toEqual([seg(1, 0, 3), seg(2, 3, 5), seg(1, 5, 8)]);
  });

  it("trims both segments when swiping across a boundary", () => {
    expect(swipe([seg(1, 0, 4), seg(3, 4, 8)], 2, 2, 6, 8)).toEqual([seg(1, 0, 2), seg(2, 2, 6), seg(3, 6, 8)]);
    // Covering a whole segment drops it.
    expect(swipe([seg(1, 0, 2), seg(3, 2, 4), seg(1, 4, 8)], 2, 1, 5, 8)).toEqual([seg(1, 0, 1), seg(2, 1, 5), seg(1, 5, 8)]);
  });

  it("swipes at the edges and clamps to the clip", () => {
    expect(swipe([seg(1, 0, 8)], 2, -2, 2, 8)).toEqual([seg(2, 0, 2), seg(1, 2, 8)]);
    expect(swipe([seg(1, 0, 8)], 2, 6, 12, 8)).toEqual([seg(1, 0, 6), seg(2, 6, 8)]);
    expect(swipe([seg(1, 0, 8)], 2, 0, 8, 8)).toEqual([seg(2, 0, 8)]);
  });

  it("merges neighbours of the same take", () => {
    expect(swipe([seg(1, 0, 2), seg(2, 2, 4), seg(1, 4, 8)], 1, 2, 4, 8)).toEqual([seg(1, 0, 8)]);
    expect(swipe([seg(1, 0, 4), seg(2, 4, 8)], 2, 3, 4, 8)).toEqual([seg(1, 0, 3), seg(2, 3, 8)]);
  });

  it("snaps the swiped span outward to the grid, relative to the clip", () => {
    expect(swipeSpan(10.3, 11.6, clip(), 1)).toEqual([2, 4]);
    expect(swipeSpan(13, 6, clip(), 1)).toEqual([0, 5]);
    expect(swipeSpan(20, 22, clip(), 1)).toBeNull();
  });

  it("sends one comp_takes, or nothing when the comp stays as it is", () => {
    expect(swipeCommand(clip(), 1, [0, 2])).toEqual({ type: "comp_takes", clip: 7, segments: [seg(1, 0, 2), seg(2, 2, 8)] });
    expect(swipeCommand(clip(), 2, [0, 2])).toBeNull();
  });
});
