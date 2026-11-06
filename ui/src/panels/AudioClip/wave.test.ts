import { describe, expect, it } from "vitest";
import { clipColumns, clipPeak, fileSpan, normalizeGain, type ClipWave } from "./wave";

// 1 s at 1 kHz in 10-frame buckets: 100 buckets of 10 ms; bucket i peaks at ±i/100.
const peaks = {
  sample_rate: 1000,
  frames_per_bucket: 10,
  min: Array.from({ length: 100 }, (_, i) => -i / 100),
  max: Array.from({ length: 100 }, (_, i) => i / 100),
};
// A 0.2 s clip from 0.3 s into the file, 10 ms a px: 20 columns.
const fwd: ClipWave = { secondsPerPx: 0.01, offsetSeconds: 0.3, clipSeconds: 0.2, reversed: false, reverseAnchor: 0 };

describe("clip waveform", () => {
  it("plays forward from the offset", () => {
    const cols = clipColumns(peaks, fwd, 0, 20, 1);
    expect(cols).toHaveLength(20);
    expect(cols[0]).toEqual({ x: 0, lo: -0.3, hi: 0.3 });
    expect(cols[19].hi).toBeCloseTo(0.49);
  });

  it("a reversed clip shows the same audio mirrored", () => {
    // Reversing keeps the audio under the clip: anchor = 2 * offset + length.
    const rev = { ...fwd, reversed: true, reverseAnchor: 2 * 0.3 + 0.2 };
    expect(fileSpan(rev)).toEqual([0.3, 0.5]);
    const cols = clipColumns(peaks, rev, 0, 20, 1);
    expect(cols).toHaveLength(20);
    expect(cols[0].x).toBe(0);
    expect(cols[0].hi).toBeCloseTo(0.49);
    expect(cols[19].hi).toBeCloseTo(0.3);
  });

  it("normalize scales the clip's peak to the target", () => {
    const peak = clipPeak(peaks, fwd);
    expect(peak).toBeCloseTo(0.49);
    expect(normalizeGain(true, 0, peak) * peak).toBeCloseTo(1);
    expect(normalizeGain(false, 0, peak)).toBe(1);
    expect(normalizeGain(true, -6, 0)).toBe(1);
  });
});
