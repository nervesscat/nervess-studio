import { describe, expect, it } from "vitest";
import { SHAPES, shapePoints } from "./shapes";

const base = { from: 4, to: 12, period: 2, lo: 0.2, hi: 0.8 };

describe("automation shapes", () => {
  it("every shape stays in its range, sorted, inside the span", () => {
    for (const { id } of SHAPES) {
      const pts = shapePoints({ ...base, shape: id, seed: 7 });
      expect(pts.length).toBeGreaterThanOrEqual(2);
      expect(pts[0].beat).toBe(4);
      expect(pts[pts.length - 1].beat).toBe(12);
      for (const p of pts) {
        expect(p.value).toBeGreaterThanOrEqual(0.2 - 1e-9);
        expect(p.value).toBeLessThanOrEqual(0.8 + 1e-9);
      }
      expect(pts.every((p, i) => i === 0 || pts[i - 1].beat <= p.beat)).toBe(true);
    }
  });

  it("draws the waves where they belong", () => {
    const sine = shapePoints({ ...base, shape: "sine" });
    expect(sine).toHaveLength(4 * 8 + 1);
    expect(sine[0].value).toBeCloseTo(0.2); // starts at the trough
    expect(sine[4].value).toBeCloseTo(0.8); // half a cycle later, the peak
    const sq = shapePoints({ ...base, shape: "square" });
    expect(sq.slice(0, 4).map((p) => [p.beat, p.value])).toEqual([[4, 0.8], [5, 0.8], [5, 0.2], [6, 0.2]]);
    const tri = shapePoints({ ...base, shape: "triangle" });
    expect(tri.slice(0, 3).map((p) => p.value)).toEqual([0.2, 0.8, 0.2]);
    expect(shapePoints({ ...base, shape: "ramp_down" })).toEqual([{ beat: 4, value: 0.8 }, { beat: 12, value: 0.2 }]);
  });

  it("random holds repeat for a seed, and an empty span draws nothing", () => {
    const a = shapePoints({ ...base, shape: "random", seed: 3 });
    expect(shapePoints({ ...base, shape: "random", seed: 3 })).toEqual(a);
    expect(a[0].value).toBe(a[1].value);
    expect(shapePoints({ ...base, shape: "sine", to: 4 })).toEqual([]);
  });
});
