import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { selectBy } from "./selectBy";

const n = (id: number, pitch: number, start: number, velocity = 0.6, length = 0.5): Note => ({ id, pitch, start, length, velocity });
// A chord at 0, then single notes; note 6 is off the 1/4 grid and quiet, note 7 out of C major.
const notes = [n(1, 60, 0), n(2, 64, 0), n(3, 67, 0), n(4, 62, 1, 0.9), n(5, 64, 2), n(6, 65, 2.6, 0.3, 0.1), n(7, 61, 3)];
const ids = (s: Set<number>) => [...s].sort((a, b) => a - b);

describe("select by", () => {
  it("every Nth step counts a chord once", () => {
    expect(ids(selectBy(notes, { kind: "every", n: 2 }))).toEqual([1, 2, 3, 5, 7]);
    expect(ids(selectBy(notes, { kind: "every", n: 2, offset: 1 }))).toEqual([4, 6]);
  });

  it("top and bottom of chords", () => {
    expect(ids(selectBy(notes, { kind: "top" }))).toEqual([3, 4, 5, 6, 7]);
    expect(ids(selectBy(notes, { kind: "bottom" }))).toEqual([1, 4, 5, 6, 7]);
  });

  it("grid, velocity, length, pitch and key", () => {
    expect(ids(selectBy(notes, { kind: "offGrid", grid: 0.25 }))).toEqual([6]);
    expect(ids(selectBy(notes, { kind: "velocityBelow", v: 0.5 }))).toEqual([6]);
    expect(ids(selectBy(notes, { kind: "velocityAbove", v: 0.8 }))).toEqual([4]);
    expect(ids(selectBy(notes, { kind: "shorterThan", beats: 0.25 }))).toEqual([6]);
    expect(ids(selectBy(notes, { kind: "samePitch", pitches: [64] }))).toEqual([2, 5]);
    expect(ids(selectBy(notes, { kind: "outOfKey", root: 0, scale: "Major" }))).toEqual([7]);
  });
});
