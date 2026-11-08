import { describe, expect, it } from "vitest";
import { bucketRange, dbToGain, peakLevel, rangePeak, secondsPerPx, waveColumns } from "./waveform";

// 1 s at 1 kHz in 10-frame buckets: 100 buckets of 10 ms; bucket i peaks at ±i/100.
const peaks = {
  sample_rate: 1000,
  frames_per_bucket: 10,
  min: Array.from({ length: 100 }, (_, i) => -i / 100),
  max: Array.from({ length: 100 }, (_, i) => i / 100),
};

describe("waveform maths", () => {
  it("converts zoom and tempo to seconds per pixel", () => {
    // 120 bpm: half a second a beat; 50 px a beat → 10 ms a pixel.
    expect(secondsPerPx(50, 120)).toBeCloseTo(0.01);
    expect(secondsPerPx(100, 60)).toBeCloseTo(0.01);
  });

  it("picks the coarsest level that still gives each column its own bucket", () => {
    expect(peakLevel(0.05)).toBe(100);
    expect(peakLevel(0.01)).toBe(100);
    expect(peakLevel(0.004)).toBe(1000);
    expect(peakLevel(0.0001)).toBe(1000);
  });

  it("maps a warped clip's columns through its warp", () => {
    // Twice as slow over its first 10 px, then at its own speed.
    const secondsAt = (px: number) => (px < 10 ? px * 0.01 : 0.1 + (px - 10) * 0.02);
    const map = { secondsPerPx: 0.02, offsetSeconds: 0, secondsAt };
    expect(bucketRange(0, 1, map, peaks)).toEqual([0, 1]);
    expect(bucketRange(10, 11, map, peaks)).toEqual([10, 12]);
    // Past the sample's end (1 s, at px 55) nothing is drawn.
    const cols = waveColumns(peaks, map, 0, 80, 1);
    expect(cols.length).toBe(55);
    expect(cols[54].hi).toBeCloseTo(0.99);
  });

  it("maps a pixel column to the buckets it covers, after the clip's offset", () => {
    const map = { secondsPerPx: 0.02, offsetSeconds: 0 };
    expect(bucketRange(0, 1, map, peaks)).toEqual([0, 2]);
    expect(bucketRange(3, 4, map, peaks)).toEqual([6, 8]);
    // Offset by a quarter second: the clip's first column is bucket 25.
    expect(bucketRange(0, 1, { ...map, offsetSeconds: 0.25 }, peaks)).toEqual([25, 27]);
    // A column narrower than a bucket still gets the one it sits in.
    expect(bucketRange(10.2, 10.4, { secondsPerPx: 0.001, offsetSeconds: 0 }, peaks)).toEqual([1, 2]);
    // Past the end of the sample.
    expect(bucketRange(60, 61, map, peaks)).toBeNull();
  });

  it("takes min and max over the covered buckets", () => {
    expect(rangePeak(peaks, 6, 8)).toEqual([-0.07, 0.07]);
    expect(rangePeak(peaks, 3, 3)).toEqual([0, 0]);
  });

  it("draws only the visible part of the sample, scaled by the clip gain", () => {
    const map = { secondsPerPx: 0.02, offsetSeconds: 0.5 };
    // The clip is 100 px wide but only 25 px (half a second) of sample is left after the offset.
    const cols = waveColumns(peaks, map, 0, 100, 1, 2);
    expect(cols).toHaveLength(25);
    expect(cols[0]).toEqual({ x: 0, lo: -1, hi: 1 });
    // A visible window inside the clip, in half-pixel columns (devicePixelRatio 2).
    const half = waveColumns(peaks, { secondsPerPx: 0.02, offsetSeconds: 0 }, 10, 12, 0.5);
    expect(half.map((c) => c.x)).toEqual([10, 10.5, 11, 11.5]);
    expect(half[0].hi).toBeCloseTo(0.2);
    expect(dbToGain(-6)).toBeCloseTo(0.501, 3);
    expect(dbToGain(Number.NaN)).toBe(1);
  });
});
