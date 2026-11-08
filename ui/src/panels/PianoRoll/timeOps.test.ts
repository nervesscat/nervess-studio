import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { insertSpace, removeSpace, repeatToFill } from "./timeOps";

const n = (id: number, pitch: number, start: number, length = 0.5): Note => ({ id, pitch, start, length, velocity: 0.8 });

describe("time edits in a clip", () => {
  it("repeats a pattern to the clip's end, a grid-rounded period apart", () => {
    const out = repeatToFill([n(1, 36, 0), n(2, 38, 1)], 8, 1);
    // Span 0..1.5 rounds up to 2 beats: copies at 2, 4 and 6.
    expect(out.map((x) => `${x.pitch}@${x.start}`)).toEqual(["36@2", "38@3", "36@4", "38@5", "36@6", "38@7"]);
    // The last copy is cut to the end.
    expect(repeatToFill([n(1, 60, 0, 1.5)], 3, 1).map((x) => [x.start, x.length])).toEqual([[2, 1]]);
    expect(repeatToFill([], 8, 1)).toEqual([]);
  });

  it("inserts space at the cursor", () => {
    const e = insertSpace([n(1, 60, 0, 2), n(2, 62, 1), n(3, 64, 3)], 1, 1);
    expect(e.update.map((x) => [x.id, x.start])).toEqual([
      [2, 2],
      [3, 4],
    ]);
  });

  it("removes space at the cursor", () => {
    const e = removeSpace([n(1, 60, 0, 2), n(2, 62, 1), n(3, 64, 3)], 1, 1);
    expect(e.remove).toEqual([2]);
    expect(e.update.map((x) => [x.id, x.start, x.length])).toEqual([
      [1, 0, 1],
      [3, 2, 0.5],
    ]);
  });
});
