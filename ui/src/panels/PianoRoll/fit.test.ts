import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { fitView } from "./fit";
import { beatToX, gridBottom, KEYS_W, pitchToY, RULER_H, type View } from "./geometry";

const view: View = { beatPx: 64, keyH: 12, scrollBeat: 10, topPitch: 100, width: 1000, height: 500 };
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
});
