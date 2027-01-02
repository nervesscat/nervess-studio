import { describe, expect, it } from "vitest";
import type { MeterFrame } from "../../api/types";
import {
  labelledTicks,
  LEVEL_TICKS,
  bandLabel,
  correlationPos,
  dbPos,
  emptyHold,
  fall,
  fmtBalance,
  fmtCorrelation,
  fmtDb,
  fmtLevel,
  fmtLufs,
  fmtWidth,
  holdPeaks,
  readMaster,
  sinceReset,
  spectrumHeights,
  SPECTRUM_MIN_DB,
} from "./helpers";

describe("meters panel helpers", () => {
  it("reads the master, treating stale frames as silence and absent fields as null", () => {
    const frame: MeterFrame = { tracks: {}, master: [0.5, 0.25] };
    expect(readMaster(frame, 1000, 1100)).toEqual({ peak: [0.5, 0.25], rms: null, analysis: null, loudness: null });
    expect(readMaster(frame, 1000, 2000)).toBeNull();
    expect(readMaster(null, 0, 0)).toBeNull();
    const full: MeterFrame = {
      ...frame,
      master_rms: [0.1, 0.1],
      master_analysis: { correlation: 1, balance: 0, width: 0, bands: [] },
      loudness: { momentary: -14, short_term: null, integrated: null, true_peak: -1 },
    };
    expect(readMaster(full, 0, 0)?.loudness?.momentary).toBe(-14);
    expect(readMaster(full, 0, 0)?.rms).toEqual([0.1, 0.1]);
  });

  it("formats dB, levels and LUFS, with a dash for missing data", () => {
    expect(fmtDb(-6)).toBe("-6.0");
    expect(fmtDb(0.44)).toBe("+0.4");
    expect(fmtDb(-0.01)).toBe("0.0");
    expect(fmtDb(-Infinity)).toBe("-inf");
    expect(fmtDb(null)).toBe("—");
    expect(fmtLufs(undefined)).toBe("—");
    expect(fmtLufs(-14.04)).toBe("-14.0");
    expect(fmtLevel(1)).toBe("0.0");
    expect(fmtLevel(0.5)).toBe("-6.0");
    expect(fmtLevel(0)).toBe("-inf");
    expect(fmtLevel(null)).toBe("—");
  });

  it("maps dB and correlation onto their scales", () => {
    expect(dbPos(-60)).toBe(0);
    expect(dbPos(6)).toBe(1);
    expect(dbPos(-27)).toBeCloseTo(0.5);
    expect(dbPos(-Infinity)).toBe(0);
    expect(dbPos(20)).toBe(1);
    expect(correlationPos(1)).toBe(1);
    expect(correlationPos(-1)).toBe(0);
    expect(correlationPos(0)).toBe(0.5);
    expect(correlationPos(null)).toBe(0.5);
    expect(correlationPos(3)).toBe(1);
  });

  it("formats the stereo figures", () => {
    expect(fmtCorrelation(0.981)).toBe("+0.98");
    expect(fmtCorrelation(-0.4)).toBe("-0.40");
    expect(fmtCorrelation(-0.001)).toBe("0.00");
    expect(fmtCorrelation(undefined)).toBe("—");
    expect(fmtBalance(0)).toBe("C");
    expect(fmtBalance(-0.12)).toBe("L 12");
    expect(fmtBalance(0.4)).toBe("R 40");
    expect(fmtWidth(0.5)).toBe("50%");
    expect(fmtWidth(null)).toBe("—");
  });

  it("turns band levels into bar heights and labels", () => {
    const h = spectrumHeights([1, 0.001, 0], 4);
    expect(h).toHaveLength(4);
    expect(h[0]).toBe(1);
    expect(h[1]).toBeCloseTo((-60 - SPECTRUM_MIN_DB) / -SPECTRUM_MIN_DB);
    expect(h[2]).toBe(0);
    expect(h[3]).toBe(0);
    expect(spectrumHeights(null, 2)).toEqual([0, 0]);
    expect(bandLabel(31.5)).toBe("31.5");
    expect(bandLabel(1000)).toBe("1k");
    expect(bandLabel(12500)).toBe("12.5k");
  });

  it("lets bars fall at a steady rate and rise at once", () => {
    expect(fall(-10, -3, 0.05)).toBe(-3);
    expect(fall(-10, -40, 0.5)).toBe(-22);
    expect(fall(-10, -12, 0.5)).toBe(-12);
    expect(fall(-Infinity, -20, 0.1)).toBe(-20);
  });

  it("holds the highest peak and the clip until reset", () => {
    let h = emptyHold();
    h = holdPeaks(h, [0.5, 1.2]);
    expect(h).toEqual({ max: [0.5, 1.2], clipped: [false, true] });
    const same = holdPeaks(h, [0.1, 0.1]);
    expect(same).toBe(h);
    expect(holdPeaks(emptyHold(), [0, 0])).toEqual(emptyHold());
  });

  it("keeps what counts since the reset once the sound has stopped", () => {
    const kept = { momentary: -17, short_term: -16, integrated: -16.2, true_peak: -1, range: 4.5 };
    expect(sinceReset(null, kept)).toEqual({ integrated: -16.2, true_peak: -1, range: 4.5 });
    expect(sinceReset(null, null)).toEqual({ integrated: null, true_peak: null, range: null });
    const now = { peak: [0.5, 0.5] as [number, number], rms: null, analysis: null, loudness: { ...kept, integrated: -15 } };
    expect(sinceReset(now, kept).integrated).toBe(-15);
  });
});

describe("the numbers on the level scale", () => {
  it("are all there on a tall one, and leave out those that would touch on a short one", () => {
    expect(labelledTicks(400, 9)).toHaveLength(LEVEL_TICKS.length);
    const short = labelledTicks(130, 9);
    expect(short).toContain(0);
    expect(short).not.toContain(-3);
    expect(short).toContain(-6);
  });
});
