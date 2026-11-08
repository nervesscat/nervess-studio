import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { DRUM_KIT } from "./drummap";
import { clampView, hitNote, notesInRect, pitchToY, RULER_H, yToPitch, yToRow, type View } from "./geometry";
import { drumRows, foldRows, pitchAtRow, rowMap, rowOf, sameRows, shiftRows } from "./rows";

const note = (id: number, pitch: number, start: number, length = 1): Note => ({ id, pitch, start, length, velocity: 0.8 });
const base: View = { beatPx: 40, keyH: 10, scrollBeat: 0, topPitch: 72, width: 800, height: 400 };

describe("row maps", () => {
  it("folds to the used pitches, in pitch order", () => {
    const m = foldRows([67, 60, 64, 60, 200]);
    expect(m.pitches).toEqual([60, 64, 67]);
    expect(rowOf(m, 64)).toBe(1);
    expect(rowOf(m, 62)).toBeNaN();
    expect(pitchAtRow(m, 2)).toBe(67);
    expect(pitchAtRow(m, 9)).toBe(67);
    expect(pitchAtRow(m, -3)).toBe(60);
    expect(foldRows([]).pitches).toEqual([60]);
  });

  it("drum rows are the kit plus any used pitch", () => {
    const m = drumRows([36, 70]);
    expect(m.pitches).toEqual([...DRUM_KIT, 70]);
    expect(sameRows(m, drumRows([70]))).toBe(true);
    expect(sameRows(m, rowMap(DRUM_KIT))).toBe(false);
  });

  it("moves notes between shown rows, stopping the group at the ends", () => {
    const m = rowMap([36, 38, 42, 46]);
    const ns = [note(1, 36, 0), note(2, 38, 1)];
    expect(shiftRows(ns, 1, m).map((n) => n.pitch)).toEqual([38, 42]);
    expect(shiftRows(ns, 5, m).map((n) => n.pitch)).toEqual([42, 46]);
    expect(shiftRows(ns, -1, m).map((n) => n.pitch)).toEqual([36, 38]);
  });
});

describe("folded geometry", () => {
  const rows = rowMap([60, 64, 67]);
  // Three rows, the top one (67) at the top of the grid.
  const v = clampView({ ...base, rows, topPitch: 50 });

  it("puts the highest pitch at the top and hides the others", () => {
    expect(v.topPitch).toBe(2);
    expect(pitchToY(67, v)).toBe(RULER_H);
    expect(pitchToY(64, v)).toBe(RULER_H + 10);
    expect(pitchToY(60, v)).toBe(RULER_H + 20);
    expect(pitchToY(62, v)).toBeNaN();
    expect(yToPitch(RULER_H + 15, v)).toBe(64);
    expect(yToRow(RULER_H + 25, v)).toBeCloseTo(0);
    // Below the last row: the bottom row.
    expect(yToPitch(RULER_H + 200, v)).toBe(60);
  });

  it("hit tests and marquees by row", () => {
    const ns = [note(1, 60, 0), note(2, 64, 0), note(3, 67, 2)];
    expect(hitNote(ns, 60, RULER_H + 15, v)?.note.id).toBe(2);
    expect(notesInRect(ns, { x0: 52, y0: RULER_H, x1: 60, y1: RULER_H + 12 }, v)).toEqual([2]);
  });

  it("drum hits have a fixed width and no resize zone", () => {
    const d = { ...v, drums: true };
    const long = [note(1, 64, 0, 4)];
    expect(hitNote(long, 52 + 100, RULER_H + 15, d)).toBeNull();
    expect(hitNote(long, 52 + 8, RULER_H + 15, d)).toEqual({ note: long[0], zone: "body" });
  });

  it("leaves the unfolded mapping alone", () => {
    expect(pitchToY(72, base)).toBe(RULER_H);
    expect(yToPitch(RULER_H + 10.5, base)).toBe(71);
    expect(clampView({ ...base, topPitch: 500 }).topPitch).toBe(127);
  });
});
