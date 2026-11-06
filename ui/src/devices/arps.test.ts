import { describe, expect, it } from "vitest";
import { arpSteps, stepMs } from "./arps";

describe("arps", () => {
  it("cycles a chord's steps across the columns", () => {
    expect(arpSteps("Major", 8)).toEqual([0, 4, 7, 0, 4, 7, 0, 4]);
    expect(arpSteps("Min7", 16)!.slice(0, 5)).toEqual([0, 3, 7, 10, 0]);
    expect(arpSteps("Off", 4)).toEqual([0, 0, 0, 0]);
    expect(arpSteps("Mystery")).toBeNull();
  });

  it("steps stay within the octave grid", () => {
    for (const c of ["Major", "Minor", "Octave", "Power", "Maj7", "Min7", "Sus4", "Dim", "Fourth"]) {
      expect(arpSteps(c)!.every((s) => s >= 0 && s <= 12), c).toBe(true);
    }
  });

  it("gives a step's length from the rate", () => {
    expect(stepMs(20)).toBe(50);
    expect(stepMs(50)).toBe(20);
  });
});
