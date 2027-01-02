import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { firstView, fitView, followMove } from "./fit";
import { drumRows } from "./rows";
import { beatToX, gridBottom, KEYS_W, pitchToY, RULER_H, type View } from "./geometry";

const view: View = { beatPx: 64, keyH: 12, scrollBeat: 10, topPitch: 100, width: 1000, height: 500 };
/** The lane under the grid. */
const VEL = view.height - gridBottom(view);
const n = (pitch: number, start: number, length: number): Note => ({ id: pitch, pitch, start, length, velocity: 0.8 });

describe("zoom to fit", () => {
  it("frames the notes in time and pitch", () => {
    const notes = [n(48, 2, 1), n(72, 9, 1)];
    const v = fitView(view, notes, 16);
    expect(v.scrollBeat).toBe(1.75);
    expect(beatToX(10.25, v)).toBeLessThanOrEqual(v.width);
    expect(beatToX(1.75, v)).toBe(KEYS_W);
    // Every note's row on screen.
    for (const p of [48, 72]) {
      expect(pitchToY(p, v)).toBeGreaterThanOrEqual(RULER_H);
      expect(pitchToY(p, v) + v.keyH).toBeLessThanOrEqual(gridBottom(v));
    }
  });

  it("frames the clip without notes, and keeps folded rows' zoom", () => {
    const v = fitView(view, [], 8);
    expect(v.scrollBeat).toBe(0);
    expect(beatToX(8, v)).toBeLessThanOrEqual(v.width);
    const folded = fitView({ ...view, rows: { pitches: [36, 38] } as unknown as View["rows"] }, [n(36, 0, 4)], 4);
    expect(folded.keyH).toBe(view.keyH);
    expect(folded.topPitch).toBe(view.topPitch);
  });

  it("opens a clip on its notes, with lower rows when they span more than fits", () => {
    const at = (w: View, row: number) => (w.topPitch - row) * w.keyH; // from the grid's top
    const short: View = { ...view, height: RULER_H + 96 + VEL, keyH: 12 };
    const near = firstView(short, [n(60, 0, 1), n(64, 1, 1)], 4);
    expect(near.keyH).toBe(12);
    const wide = firstView(short, [n(60, 0, 1), n(71, 2, 1)], 4);
    expect(wide.keyH).toBe(7);
    for (const [w, lo, hi] of [[near, 60, 64], [wide, 60, 71]] as const) {
      expect(at(w, hi)).toBeGreaterThanOrEqual(0);
      expect(at(w, lo) + w.keyH).toBeLessThanOrEqual(96);
    }
  });

  it("keeps the top note clear of the chord names over the grid", () => {
    const notes = [n(60, 0, 4), n(67, 0, 4)];
    for (const v of [firstView({ ...view, height: RULER_H + 100 + VEL }, notes, 4, 15), fitView(view, notes, 4, 0.25, 15)])
      expect(pitchToY(67, v)).toBeGreaterThanOrEqual(RULER_H + 15);
  });

  it("shows chords of a tenth and more whole in a laptop's short roll", () => {
    const notes = [n(59, 0, 4), n(77, 4, 4)];
    const short = { ...view, height: RULER_H + 94 + VEL, keyH: 12 };
    for (const v of [firstView(short, notes, 8, 14), fitView(short, notes, 8, 0.25, 14)]) {
      expect(pitchToY(77, v)).toBeGreaterThanOrEqual(RULER_H + 14);
      expect(pitchToY(59, v) + v.keyH).toBeLessThanOrEqual(gridBottom(v));
    }
  });

  it("opens an empty drum clip at the kick", () => {
    const rows = drumRows([]);
    const w = firstView({ ...view, rows, height: RULER_H + 96 + VEL, keyH: 12 }, [], 4);
    expect((w.topPitch - 0) * w.keyH + w.keyH).toBeCloseTo(96); // the bottom row ends at the grid's bottom
  });

  it("opens a drum clip with rows high enough to read, the lowest hits in sight", () => {
    const short = { ...view, height: RULER_H + VEL + 95, rows: drumRows([]) } as View;
    const v = firstView(short, [n(36, 0, 0.25), n(49, 1, 0.25)], 4);
    expect(v.keyH).toBeGreaterThanOrEqual(11);
    expect(pitchToY(36, v) + v.keyH).toBeLessThanOrEqual(gridBottom(v) + 0.01);
    expect(pitchToY(36, v)).toBeGreaterThan(gridBottom(v) - 2 * v.keyH);
  });
});

describe("notes moved by key", () => {
  const inSight = (p: number, v: View) => pitchToY(p, v) >= RULER_H && pitchToY(p, v) + v.keyH <= gridBottom(v);
  it("stay in sight on the side they move to", () => {
    const notes = [n(90, 11, 1), n(96, 12, 1)];
    for (const dp of [12, -40]) {
      const v = followMove(view, notes, dp, 0);
      expect(inSight((dp > 0 ? 96 : 90) + dp, v)).toBe(true);
    }
    expect(beatToX(13 + 40, followMove(view, notes, 0, 40))).toBeLessThanOrEqual(view.width);
    expect(followMove(view, notes, 0, -4).scrollBeat).toBeLessThanOrEqual(7);
  });
  it("leave the view alone when they fit, or were out of sight before", () => {
    expect(followMove(view, [n(90, 11, 1)], 2, 0.25)).toEqual(view);
    expect(followMove(view, [n(110, 1, 1)], 2, -0.25)).toEqual(view);
  });
});
