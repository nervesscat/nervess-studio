import { describe, expect, it } from "vitest";
import type { Clip } from "../../api/types";
import { beatToX, clipsInRect, gridStep, hitClip, loopFrom, moveDelta, resizeLength, xToBeat, zoomAt, type View } from "./geometry";

const v: View = { pxPerBeat: 20, scrollX: 40, scrollY: 0, trackH: 50 };
const clip = (id: number, track: number, start: number, length: number): Clip => ({
  id,
  track,
  name: "",
  start,
  length,
  content: { type: "midi", notes: [] },
});
const rowOf = (t: number) => [10, 11].indexOf(t);

describe("playlist geometry", () => {
  it("maps beats to pixels and back", () => {
    expect(beatToX(4, v)).toBe(40);
    expect(xToBeat(40, v)).toBe(4);
  });
  it("hits clip bodies and the resize edge", () => {
    const clips = [clip(1, 10, 4, 4), clip(2, 11, 0, 8)];
    expect(hitClip(clips, rowOf, 50, 20, v)).toMatchObject({ clip: { id: 1 }, zone: "body" });
    expect(hitClip(clips, rowOf, 118, 20, v)).toMatchObject({ clip: { id: 1 }, zone: "end" });
    expect(hitClip(clips, rowOf, 50, 70, v)).toMatchObject({ clip: { id: 2 } });
    expect(hitClip(clips, rowOf, 30, 20, v)).toBeNull();
  });
  it("selects with a marquee drawn in any direction", () => {
    const clips = [clip(1, 10, 4, 4), clip(2, 11, 0, 8)];
    expect(clipsInRect(clips, rowOf, { x: 200, y: 10, w: -160, h: 20 }, v)).toEqual([1]);
    expect(clipsInRect(clips, rowOf, { x: 45, y: 10, w: 5, h: 60 }, v)).toEqual([1, 2]);
  });
  it("snaps moves and keeps clips in range", () => {
    const g = { start: 4, row: 0 };
    expect(moveDelta(g, [g], 1.3, 0, 1, 2)).toEqual({ dBeats: 1, dRows: 0 });
    expect(moveDelta(g, [g, { start: 1, row: 1 }], -6, 3, 1, 2)).toEqual({ dBeats: -1, dRows: 0 });
    expect(moveDelta(g, [g], 0.3, 1, 0, 2)).toEqual({ dBeats: 0.3, dRows: 1 });
  });
  it("resizes on the grid with a minimum length", () => {
    expect(resizeLength(4, 4, 1.4, 1)).toBe(5);
    expect(resizeLength(4, 4, -10, 1)).toBe(1);
    expect(resizeLength(4, 4, -10, 0)).toBe(0.0625);
  });
  it("zooms around the anchor and picks a readable grid", () => {
    const z = zoomAt(v, 2, 100);
    expect(xToBeat(100, z)).toBeCloseTo(xToBeat(100, v));
    expect(gridStep(20, 4)).toBe(0.5);
    expect(gridStep(2, 4)).toBe(8);
  });
  it("builds loop regions in either direction", () => {
    expect(loopFrom(9.5, 2.2, 1)).toEqual([2, 10]);
    expect(loopFrom(3, 3, 1)).toBeNull();
  });
});
