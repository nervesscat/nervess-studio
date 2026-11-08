import { describe, expect, it } from "vitest";
import { grownLength, stepBack, stepKeyDown, stepKeyUp, stepRest, stepStart } from "./stepInput";

describe("step input", () => {
  it("a single key makes a note at the cursor and moves it on when released", () => {
    let r = stepKeyDown(stepStart(2), 60, 0.7, 0.5);
    expect(r.commit).toEqual([]);
    r = stepKeyUp(r.state, 60, 0.5);
    expect(r.commit).toEqual([{ pitch: 60, start: 2, length: 0.5, velocity: 0.7 }]);
    expect(r.state.cursor).toBe(2.5);
  });

  it("keys held together are one chord on one step", () => {
    let s = stepKeyDown(stepStart(0), 60, 1, 1).state;
    s = stepKeyDown(s, 64, 1, 1).state;
    let r = stepKeyUp(s, 60, 1);
    expect(r.commit).toEqual([]);
    r = stepKeyDown(r.state, 67, 1, 1);
    r = stepKeyUp(r.state, 64, 1);
    r = stepKeyUp(r.state, 67, 1);
    expect(r.commit.map((n) => n.pitch)).toEqual([60, 64, 67]);
    expect(r.commit.every((n) => n.start === 0)).toBe(true);
    expect(r.state.cursor).toBe(1);
  });

  it("gate shortens the notes; rests and back move the cursor", () => {
    let r = stepKeyDown(stepStart(0), 60, 1, 1, 0.5);
    expect(r.state.chord[0].length).toBe(0.5);
    r = stepRest(r.state, 1);
    expect(r.commit).toHaveLength(1);
    expect(r.state.cursor).toBe(1);
    expect(stepBack(r.state, 0.25).cursor).toBe(0.75);
    expect(stepBack(stepStart(0.1), 0.25).cursor).toBe(0);
    // A key up with nothing played (released after a rest) commits nothing.
    expect(stepKeyUp(r.state, 60, 1).commit).toEqual([]);
  });

  it("the clip grows to whole bars", () => {
    expect(grownLength(4, 3, 4)).toBe(4);
    expect(grownLength(4, 4.25, 4)).toBe(8);
    expect(grownLength(4, 8, 4)).toBe(8);
  });
});
