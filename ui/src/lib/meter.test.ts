import { describe, expect, it } from "vitest";
import { barAt, barStart, formatPositionIn, gridLines, meterAt, meterRuns, parsePositionIn, snapToBar } from "./meter";

// 2 bars of 4/4, then 7/8 (3.5 beats a bar) from beat 8, then 3/4 from beat 15.
const runs = meterRuns([4, 4], [
  { beat: 15, numerator: 3, denominator: 4 },
  { beat: 8, numerator: 7, denominator: 8 },
]);

describe("meter", () => {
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
    expect(inside).toEqual([8, 9, 10, 11, 11.5]);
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
});
