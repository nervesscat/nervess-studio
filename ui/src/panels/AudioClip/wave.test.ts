import { describe, expect, it } from "vitest";
import { clipColumns, clipPeak, clipRms, fileSpan, normalizeGain, normalizeGainFor, type ClipWave } from "./wave";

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

  it("approximates the RMS from the peaks as sines of each bucket's swing", () => {
    const flat = { sample_rate: 1000, frames_per_bucket: 10, min: Array(100).fill(-0.5), max: Array(100).fill(0.5) };
    expect(clipRms(flat, fwd)).toBeCloseTo(0.5 / Math.SQRT2);
    // Buckets 30..49 peak at ±0.30..0.49.
    const want = Math.sqrt(Array.from({ length: 20 }, (_, i) => ((30 + i) / 100) ** 2).reduce((a, b) => a + b) / 20 / 2);
    expect(clipRms(peaks, fwd)).toBeCloseTo(want);
    expect(clipRms(peaks, { ...fwd, offsetSeconds: 5 })).toBe(0);
  });

  it("loudness modes meet the target, the peak kept under the ceiling", () => {
    const levels = { mode: "rms" as const, peakDb: 0, loudnessDb: -20, peak: 0.5, rms: 0.05 };
    // RMS 0.05 (-26 dBFS) to -20 dBFS: x2, the peak to 1.0, right at the ceiling.
    expect(normalizeGainFor(true, levels)).toBeCloseTo(0.1 / 0.05);
    // A -6 dB ceiling wins: the peak only comes up to 0.5.
    expect(normalizeGainFor(true, { ...levels, peakDb: -6 })).toBeCloseTo(10 ** (-6 / 20) / 0.5);
    expect(normalizeGainFor(true, { ...levels, mode: "lufs" })).toBeCloseTo(2);
    // Peak mode ignores the loudness target; off and silence leave the clip alone.
    expect(normalizeGainFor(true, { ...levels, mode: "peak" })).toBeCloseTo(2);
    expect(normalizeGainFor(true, { ...levels, mode: "peak", loudnessDb: -40 })).toBe(normalizeGain(true, 0, 0.5));
    expect(normalizeGainFor(false, levels)).toBe(1);
    expect(normalizeGainFor(true, { ...levels, peak: 0, rms: 0 })).toBe(1);
  });
});
