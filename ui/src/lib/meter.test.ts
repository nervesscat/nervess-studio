import { describe, expect, it } from "vitest";
import { snapStep } from "./time";
import { barAt, barStart, formatPositionIn, gridLines, meterAt, meterRuns, parsePositionIn, snapInMeter, snapToBar, stepBarIn, stepInMeter } from "./meter";

// 2 bars of 4/4, then 7/8 (3.5 beats a bar) from beat 8, then 3/4 from beat 15.
const runs = meterRuns([4, 4], [
  { beat: 15, numerator: 3, denominator: 4 },
  { beat: 8, numerator: 7, denominator: 8 },
]);

describe("meter", () => {
  it("steps the playhead bar by bar", () => {
    expect(stepBarIn(meterRuns([4, 4]), 0, 1)).toBe(4);
    expect(stepBarIn(meterRuns([4, 4]), 4, 1)).toBe(8);
    expect(stepBarIn(meterRuns([4, 4]), 5.5, 1)).toBe(8);
    expect(stepBarIn(meterRuns([4, 4]), 5.5, -1)).toBe(4);
    expect(stepBarIn(meterRuns([4, 4]), 4, -1)).toBe(0);
    expect(stepBarIn(meterRuns([4, 4]), 0, -1)).toBe(0);
    expect(stepBarIn(meterRuns([4, 4]), 7.9999999, 1)).toBe(12);
    expect(stepBarIn(meterRuns([3, 4]), 3, -1)).toBe(0);
    // Through the changes: 4/4, 7/8 from beat 8, 3/4 from beat 15.
    expect(stepBarIn(runs, 8, 1)).toBe(11.5);
    expect(stepBarIn(runs, 15, 1)).toBe(18);
    expect(stepBarIn(runs, 15, -1)).toBe(11.5);
  });

  it("snaps to the lines of the meter in force, counted from its change", () => {
    // A bar: 4 beats at first, 3.5 from beat 8, 3 from beat 15.
    expect([5, 10, 12, 19].map((b) => snapInMeter(runs, b, 4, "floor"))).toEqual([4, 8, 11.5, 18]);
    expect(snapInMeter(runs, 14, 4)).toBe(15);
    expect(snapInMeter(runs, 17, 4, "ceil")).toBe(18);
    // A beat is an eighth in 7/8.
    expect(snapInMeter(runs, 9.2, 1, "floor")).toBe(9);
    expect(snapInMeter(runs, 9.6, 1, "floor")).toBe(9.5);
    expect(snapInMeter(runs, 9.7, 0)).toBe(9.7);
  });

  it("counts bars through the meter changes as the core does", () => {
    expect(runs.map((r) => [r.at, r.len, r.firstBar])).toEqual([
      [0, 4, 1],
      [8, 3.5, 3],
      [15, 3, 5],
    ]);
    expect(barStart(runs, 1)).toBe(0);
    expect(barStart(runs, 3)).toBe(8);
    expect(barStart(runs, 4)).toBe(11.5);
    expect(barStart(runs, 6)).toBe(18);
    expect(barAt(runs, 12)).toEqual({ bar: 4, into: 0.5 });
    expect(barAt(runs, 16)).toEqual({ bar: 5, into: 1 });
    expect(meterAt(runs, 9)).toEqual([7, 8]);
    expect(meterAt(runs, 2)).toEqual([4, 4]);
    expect(snapToBar(runs, 14, true)).toBe(15);
    expect(snapToBar(runs, 13, true)).toBe(11.5);
    expect(snapToBar(runs, 9)).toBe(8);
  });

  it("starts a new bar where a change falls inside one", () => {
    const odd = meterRuns([4, 4], [{ beat: 6, numerator: 3, denominator: 4 }]);
    // Bar 2 is cut short at beat 6; bar 3 starts there.
    expect(barStart(odd, 3)).toBe(6);
    expect(barAt(odd, 5)).toEqual({ bar: 2, into: 1 });
  });

  it("lays grid lines on the bars of each meter", () => {
    const bars = gridLines(runs, 0, 18, 100).filter((l) => l.bar);
    expect(bars.map((l) => [l.beat, l.number])).toEqual([
      [0, 1],
      [4, 2],
      [8, 3],
      [11.5, 4],
      [15, 5],
      [18, 6],
    ]);
    // Beats inside a 7/8 bar stop at the bar's end.
    const inside = gridLines(runs, 8, 11.5, 1).map((l) => l.beat);
    expect(inside).toEqual([8, 8.5, 9, 9.5, 10, 10.5, 11, 11.5]);
    // Every second bar when zoomed out (the first bar of a meter always shows).
    expect(gridLines(runs, 0, 18, 100, 2).map((l) => l.number)).toEqual([1, 3, 5]);
  });

  it("writes and reads positions through the meter changes", () => {
    // Beat 12 is half a beat into bar 4 (7/8: eighth-note beats, so its second beat).
    expect(formatPositionIn(runs, 12)).toBe("4:2:000");
    expect(formatPositionIn(runs, 16)).toBe("5:2:000");
    expect(parsePositionIn(runs, "4:2")).toBe(12);
    expect(parsePositionIn(runs, "6")).toBe(18);
    expect(parsePositionIn(runs, "x")).toBeNull();
  });

  it("a grid step is as long as the meter there makes it", () => {
    const runs = meterRuns([7, 8], [{ beat: 28, numerator: 3, denominator: 4 }]);
    expect([stepInMeter(runs, 0, 3.5), stepInMeter(runs, 28, 3.5), stepInMeter(runs, 28, 0.5)]).toEqual([3.5, 3, 1]);
  });

  it("draws lines exactly where Auto snaps", () => {
    for (const px of [1, 6, 11, 14, 22, 30, 60, 200]) {
      const step = snapStep("auto", [4, 4], px);
      for (const l of gridLines(runs, 0, 30, step, Math.round(step / 4))) expect(snapInMeter(runs, l.beat, step)).toBeCloseTo(l.beat, 6);
    }
    const seven = meterRuns([7, 8]);
    for (const l of gridLines(seven, 0, 14, 1)) expect(snapInMeter(seven, l.beat, 1)).toBeCloseTo(l.beat, 6);
    expect([snapInMeter(seven, 3.4, 1), snapInMeter(seven, 3.2, 1), snapInMeter(seven, 3.4, 1, "floor"), snapInMeter(seven, 3.2, 1, "ceil")]).toEqual([3.5, 3, 3, 3.5]);
    // 7/8 zoomed out: quarters, not straight to whole bars.
    expect(snapStep("auto", [7, 8], 22)).toBe(1);
  });
});
