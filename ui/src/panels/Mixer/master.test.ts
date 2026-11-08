import { describe, expect, it } from "vitest";
import { addReading, clearLog, emptyLog, fmtLu, integratedOf, rangeOf } from "./master";

describe("master section loudness", () => {
  it("integrates a steady level and has no range", () => {
    const log = emptyLog();
    for (let i = 0; i < 100; i++) addReading(log, -20, -20);
    expect(integratedOf(log)).toBeCloseTo(-20, 1);
    expect(rangeOf(log)).toBeCloseTo(0, 1);
  });

  it("power-averages two levels and reads their spread as the range", () => {
    const log = emptyLog();
    for (let i = 0; i < 100; i++) addReading(log, -20, -20);
    for (let i = 0; i < 100; i++) addReading(log, -30, -30);
    // 10·log10((10^-2 + 10^-3) / 2) = -22.6
    expect(integratedOf(log)).toBeCloseTo(-22.6, 1);
    expect(rangeOf(log)).toBeCloseTo(10, 1);
  });

  it("gates silence and quiet tails out", () => {
    const log = emptyLog();
    for (let i = 0; i < 50; i++) addReading(log, -14, -14);
    for (let i = 0; i < 500; i++) addReading(log, -90, null);
    for (let i = 0; i < 50; i++) addReading(log, -40, -50);
    // -40 is more than 10 LU under the mean: relatively gated out of the integrated figure.
    expect(integratedOf(log)).toBeCloseTo(-14, 1);
    // -50 is more than 20 LU under the short-term mean: out of the range too.
    expect(rangeOf(log)).toBeCloseTo(0, 1);
  });

  it("starts and resets empty", () => {
    const log = emptyLog();
    expect(integratedOf(log)).toBeNull();
    expect(rangeOf(log)).toBeNull();
    expect(fmtLu(rangeOf(log))).toBe("—");
    addReading(log, -10, -10);
    expect(integratedOf(log)).not.toBeNull();
    clearLog(log);
    expect(integratedOf(log)).toBeNull();
    expect(fmtLu(7.44)).toBe("7.4");
  });
});
