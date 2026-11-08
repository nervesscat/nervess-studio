import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { loopSpan, toggleLoop } from "./loopRange";

const n = (start: number, length: number): Note => ({ id: start, pitch: 60, start, length, velocity: 0.8 });

describe("loop the selection", () => {
  it("widens the notes' span to the grid, in song time", () => {
    expect(loopSpan([n(1.1, 0.5), n(2, 0.3)], 8, 16, 1)).toEqual([9, 11]);
    expect(loopSpan([n(0.5, 0.01)], 0, 4, 0.25)).toEqual([0.5, 0.75]);
    // Snap off: sixteenths.
    expect(loopSpan([n(0.3, 0.1)], 0, 4, 0)).toEqual([0.25, 0.5]);
  });

  it("loops the whole clip without notes, and toggles off the same loop", () => {
    expect(loopSpan([], 4, 8, 1)).toEqual([4, 12]);
    expect(toggleLoop([4, 12], [4, 12])).toBeNull();
    expect(toggleLoop([0, 4], [4, 12])).toEqual([4, 12]);
    expect(toggleLoop(null, [4, 12])).toEqual([4, 12]);
  });
});
