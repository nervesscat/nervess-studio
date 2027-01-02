import { describe, expect, it } from "vitest";
import { DEFAULT_LANE_PREFS, laneRoom, MIN_H } from "./ControllerStrip";
import { RULER_H, VEL_H } from "./geometry";

const open = { ...DEFAULT_LANE_PREFS, lane: "cc:1", height: 96 };

describe("an open controller lane", () => {
  it("leaves the velocity lane alone while there is room for both", () => {
    expect(laneRoom(600, open)).toMatchObject({ velocity: true });
    expect(laneRoom(170, DEFAULT_LANE_PREFS).velocity).toBe(true);
  });

  it("takes the velocity lane's place in a short roll, and keeps the notes in sight", () => {
    const { velocity, max } = laneRoom(172, open);
    expect(velocity).toBe(false);
    expect(172 - RULER_H - max).toBeGreaterThanOrEqual(96);
  });

  it("gives way to the automation lane too", () => {
    expect(laneRoom(122, DEFAULT_LANE_PREFS, true).velocity).toBe(false);
    expect(laneRoom(300, DEFAULT_LANE_PREFS, true).velocity).toBe(true);
  });

  it("never grows over the notes, nor shrinks to nothing", () => {
    const { max } = laneRoom(600, open);
    expect(600 - RULER_H - VEL_H - max).toBeGreaterThanOrEqual(96);
    expect(laneRoom(60, open).max).toBe(MIN_H);
  });
});
