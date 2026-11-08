import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { extendStroke, paintedNotes, paintSpacing, startStroke, stepsBetween } from "./paint";

describe("paint tool", () => {
  it("spaces stamps by the grid, or by the note when it is longer", () => {
    expect(paintSpacing(0.25, 0.25)).toBe(0.25);
    expect(paintSpacing(0.25, 0.1)).toBe(0.25);
    expect(paintSpacing(0.25, 0.6)).toBe(0.75);
    expect(paintSpacing(0, 0.6)).toBe(0.6);
  });

  it("walks the steps either way", () => {
    expect(stepsBetween(0, 3)).toEqual([1, 2, 3]);
    expect(stepsBetween(2, -1)).toEqual([1, 0, -1]);
    expect(stepsBetween(1, 1)).toEqual([]);
  });

  it("stamps one note per step along the drag, at the pitch of the moment", () => {
    const s = startStroke(1, 0.5, [60], 0.5, 0.7);
    expect(extendStroke(s, 1.2, [60])).toBe(false); // same step
    expect(extendStroke(s, 2.1, [62])).toBe(true); // a fast move fills steps 1 and 2
    expect(s.notes.map((n) => [n.pitch, n.start])).toEqual([
      [60, 1],
      [62, 1.5],
      [62, 2],
    ]);
    // Back over stamped steps: nothing new; before the start: new stamps, never below 0.
    expect(extendStroke(s, 1.4, [64])).toBe(false);
    extendStroke(s, -3, [64]);
    expect(s.notes.map((n) => n.start)).toEqual([1, 1.5, 2, 0.5, 0]);
    expect(new Set(s.notes.map((n) => n.id)).size).toBe(s.notes.length);
    expect(s.notes.every((n) => n.id < 0 && n.length === 0.5 && n.velocity === 0.7)).toBe(true);
  });

  it("stamps the chord and skips notes that are already there", () => {
    const s = startStroke(0, 1, [60, 64, 67], 1, 0.8);
    extendStroke(s, 1, [60, 64, 67]);
    expect(s.notes).toHaveLength(6);
    const existing: Note[] = [{ id: 9, pitch: 64, start: 1, length: 1, velocity: 0.5 }];
    expect(paintedNotes(s, existing)).toHaveLength(5);
  });
});
