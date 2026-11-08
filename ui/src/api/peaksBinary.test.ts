import { describe, expect, it } from "vitest";
import { decodePeaks } from "./peaksBinary";

/** The bytes studio-files writes (see its peaks_as_bytes test). */
function encode(sr: number, ch: number, fpb: number, frames: number, min: number[], max: number[]) {
  const n = min.length;
  const buf = new ArrayBuffer(32 + n * 4);
  const v = new DataView(buf);
  "NPK1".split("").forEach((c, i) => v.setUint8(i, c.charCodeAt(0)));
  [sr, ch, fpb, n, 0].forEach((x, i) => v.setUint32(4 + i * 4, x, true));
  v.setFloat64(24, frames, true);
  min.forEach((x, i) => v.setInt16(32 + i * 2, Math.round(x * 32767), true));
  max.forEach((x, i) => v.setInt16(32 + n * 2 + i * 2, Math.round(x * 32767), true));
  return buf;
}

describe("decodePeaks", () => {
  it("reads the header and both arrays", () => {
    const p = decodePeaks(encode(48_000, 2, 480, 24_000, [-1, -0.5, 0], [1, 0.5, 0.25]), "a.wav");
    expect(p).toMatchObject({ path: "a.wav", sample_rate: 48_000, channels: 2, frames_per_bucket: 480, frames: 24_000, seconds: 0.5 });
    expect(p.min.length).toBe(3);
    expect(p.min[0]).toBeCloseTo(-1, 4);
    expect(p.min[1]).toBeCloseTo(-0.5, 4);
    expect(p.max[2]).toBeCloseTo(0.25, 4);
  });

  it("refuses something else", () => {
    expect(() => decodePeaks(new TextEncoder().encode('{"error":"x"}').buffer as ArrayBuffer, "a")).toThrow();
    const short = encode(48_000, 1, 480, 960, [0, 0], [0, 0]).slice(0, 36);
    expect(() => decodePeaks(short, "a")).toThrow(/cut short/);
  });
});
