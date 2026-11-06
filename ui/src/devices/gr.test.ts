import { describe, expect, it } from "vitest";
import { liveReduction } from "./GrMeter";

describe("live gain reduction", () => {
  const frame = { tracks: {}, master: [0, 0] as [number, number], reduction: { "7": 6.5 } };
  it("reads its device's reduction from a fresh frame", () => {
    expect(liveReduction(frame, 1000, 1100, 7)).toBe(6.5);
    expect(liveReduction(frame, 1000, 1100, 8)).toBe(0);
  });
  it("is 0 for a stale frame, no frame, or a frame without reductions", () => {
    expect(liveReduction(frame, 1000, 1500, 7)).toBe(0);
    expect(liveReduction(null, 0, 0, 7)).toBe(0);
    expect(liveReduction({ tracks: {}, master: [0, 0] }, 1000, 1000, 7)).toBe(0);
  });
});
