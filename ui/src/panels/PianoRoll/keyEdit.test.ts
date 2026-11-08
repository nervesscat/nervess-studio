import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { stepLength, stepVelocity, walkSelection } from "./keyEdit";

const n = (id: number, pitch: number, start: number, length = 0.5, velocity = 0.8): Note => ({ id, pitch, start, length, velocity });

describe("keyboard note editing", () => {
  it("steps lengths and never goes under the grid from above it", () => {
    expect(stepLength([n(1, 60, 0, 0.5)], 0.25, 0.25)[0].length).toBe(0.75);
    expect(stepLength([n(1, 60, 0, 0.5)], -0.25, 0.25)[0].length).toBe(0.25);
    expect(stepLength([n(1, 60, 0, 0.25)], -0.25, 0.25)[0].length).toBe(1 / 64);
  });

  it("steps velocities inside 1..100 %", () => {
    expect(stepVelocity([n(1, 60, 0, 1, 0.98)], 0.05)[0].velocity).toBe(1);
    expect(stepVelocity([n(1, 60, 0, 1, 0.03)], -0.05)[0].velocity).toBe(0.01);
  });

  it("walks the selection note by note, wrapping", () => {
    const notes = [n(3, 64, 1), n(1, 60, 0), n(2, 67, 0), n(4, 62, 2)];
    expect(walkSelection(notes, new Set(), 1)).toBe(1);
    expect(walkSelection(notes, new Set(), -1)).toBe(4);
    expect(walkSelection(notes, new Set([1]), 1)).toBe(2);
    expect(walkSelection(notes, new Set([2, 3]), 1)).toBe(4);
    expect(walkSelection(notes, new Set([4]), 1)).toBe(1);
    expect(walkSelection(notes, new Set([1]), -1)).toBe(4);
    expect(walkSelection([], new Set(), 1)).toBeNull();
  });
});
