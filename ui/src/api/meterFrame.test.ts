import { describe, expect, it } from "vitest";
import { meterFrameOf } from "./client";

describe("meter frames from the socket", () => {
  it("keeps the effects' gain reduction and the master's analysis", () => {
    const f = meterFrameOf({ tracks: { "1": [0.5, 0.4] }, master: [0.2, 0.3], reduction: { "7": 4.5 } });
    expect(f.reduction).toEqual({ "7": 4.5 });
    expect(f.tracks["1"]).toEqual([0.5, 0.4]);
  });
  it("keeps each track's RMS", () => {
    const f = meterFrameOf({ tracks: { "1": [0.5, 0.4] }, track_rms: { "1": [0.2, 0.1] }, master: [0.5, 0.4] });
    expect(f.track_rms).toEqual({ "1": [0.2, 0.1] });
  });
  it("fills what a quiet frame leaves out", () => {
    const f = meterFrameOf({});
    expect(f.tracks).toEqual({});
    expect(f.master).toEqual([0, 0]);
    expect(f.reduction).toBeUndefined();
  });
});
