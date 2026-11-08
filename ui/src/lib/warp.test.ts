import { describe, expect, it } from "vitest";
import type { Warp, WarpMarker } from "../api/types";
import { PLAIN_WARP, clampMarkerBeat, segmentBpms, snapClipBeat, warpBadge, warpMap, withMarkerBeat } from "./warp";

const mk = (id: number, sample_seconds: number, beat: number): WarpMarker => ({ id, sample_seconds, beat });
const warp = (w: Partial<Warp>): Warp => ({ ...PLAIN_WARP, enabled: true, ...w });

describe("warpMap", () => {
  it("places the sample by its offset and original tempo without markers", () => {
    const m = warpMap(warp({ original_bpm: 90 }), 2, 120);
    expect(m.secondsAt(0)).toBeCloseTo(2);
    expect(m.secondsAt(3)).toBeCloseTo(4);
    expect(m.beatAt(4)).toBeCloseTo(3);
    expect(warpMap(PLAIN_WARP, 0, 120).secondsAt(2)).toBeCloseTo(1);
  });

  it("stretches between markers and extends the outer segments (as the Rust map)", () => {
    const m = warpMap(warp({ original_bpm: 120, markers: [mk(1, 1, 0), mk(2, 2, 4), mk(3, 4, 6)] }), 0, 120);
    expect(m.beatAt(1.5)).toBeCloseTo(2);
    expect(m.beatAt(3)).toBeCloseTo(5);
    expect(m.beatAt(0.5)).toBeCloseTo(-2);
    expect(m.beatAt(5)).toBeCloseTo(7);
    for (const s of [0.25, 1, 1.7, 3.3, 6]) expect(m.secondsAt(m.beatAt(s))).toBeCloseTo(s, 9);
    expect(m.speedAt(1)).toBeCloseTo(4);
  });

  it("pins one marker at the original tempo", () => {
    const m = warpMap(warp({ original_bpm: 60, markers: [mk(1, 3, 1)] }), 0, 120);
    expect(m.secondsAt(0)).toBeCloseTo(2);
  });
});

describe("marker editing helpers", () => {
  it("snaps to the arrangement grid", () => {
    expect(snapClipBeat(1.2, 0.5, 1)).toBeCloseTo(1.5);
    expect(snapClipBeat(1.2, 0.5, 0)).toBe(1.2);
  });

  it("keeps a dragged marker between its neighbours", () => {
    const ms = [mk(1, 0, 0), mk(2, 1, 2), mk(3, 2, 4)];
    expect(clampMarkerBeat(ms, 1, 10)).toBeLessThan(4);
    expect(clampMarkerBeat(ms, 1, -10)).toBeGreaterThan(0);
    expect(withMarkerBeat(ms, 3, 9)[2].beat).toBe(9);
    expect(withMarkerBeat(ms, 2, 3)[1].beat).toBe(3);
  });

  it("reads each segment's tempo", () => {
    expect(segmentBpms([mk(1, 0, 0), mk(2, 2, 4)])).toEqual([120, null]);
  });
});

describe("warpBadge", () => {
  it("says how a clip is warped and pitched in a few characters", () => {
    expect(warpBadge(undefined)).toBe("");
    expect(warpBadge(PLAIN_WARP)).toBe("");
    expect(warpBadge(warp({ original_bpm: 96 }))).toBe("♩96");
    expect(warpBadge({ ...PLAIN_WARP, transpose: -1, cents: 50 })).toBe("-0.5st");
    expect(warpBadge(warp({ original_bpm: 87.25, transpose: 3 }))).toBe("♩87.3 +3st");
  });
});
