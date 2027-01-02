import { describe, expect, it } from "vitest";
import { recordedSpan } from "./RecordingBlocks";

describe("the block that shows a recording", () => {
  it("runs from the start to the playhead, and from the loop's start on the next pass", () => {
    expect(recordedSpan(4, 6, null, null)).toEqual([4, 6]);
    expect(recordedSpan(4, 4, null, null)).toBeNull();
    expect(recordedSpan(4, 1, [0, 8], null)).toEqual([0, 1]);
  });
  it("leaves out the pre-roll and what is outside the punch region", () => {
    expect(recordedSpan(4, 1, [0, 8], null, false)).toBeNull();
    expect(recordedSpan(0, 6, null, [2, 4])).toEqual([2, 4]);
    expect(recordedSpan(0, 1, null, [2, 4])).toBeNull();
  });
});
