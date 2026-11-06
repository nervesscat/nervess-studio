import { describe, expect, it } from "vitest";
import { TABLE_SHAPES, WAVES, frame, frameIndex, waveAt } from "./wavetables";

const peak = (w: number[]) => Math.max(...w.map(Math.abs));
const diff = (a: number[], b: number[]) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));

describe("wavetables", () => {
  it("has the synth's eight tables", () => {
    expect(Object.keys(TABLE_SHAPES)).toEqual(["Upper Waves", "PWM", "Vocal", "Sync Sweep", "Organ", "FM Digital", "Metallic", "Resonant"]);
  });

  it("normalised waves stay in -1..1, peak at 1, without DC", () => {
    for (const [name, shape] of Object.entries(TABLE_SHAPES)) {
      for (const i of [0, 20, 41, WAVES - 1]) {
        const w = frame(shape, i, 128);
        expect(w.every((v) => v >= -1 - 1e-9 && v <= 1 + 1e-9), name).toBe(true);
        expect(peak(w), name).toBeCloseTo(1, 6);
        expect(Math.abs(w.reduce((a, b) => a + b, 0) / w.length), name).toBeLessThan(1e-9);
      }
    }
  });

  it("position changes the shape in every table", () => {
    for (const [name, shape] of Object.entries(TABLE_SHAPES)) {
      expect(diff(waveAt(shape, 0, false), waveAt(shape, 1, false)), name).toBeGreaterThan(0.1);
    }
    // The first Upper Wave is a sine.
    const sine = frame(TABLE_SHAPES["Upper Waves"], 0, 64);
    expect(diff(sine, sine.map((_, i) => Math.sin((2 * Math.PI * i) / 64)))).toBeLessThan(1e-6);
  });

  it("reads the nearest wave, or blends two when interpolating", () => {
    const s = TABLE_SHAPES.PWM;
    expect(frameIndex(0.5)).toBe(32);
    expect(waveAt(s, 0.5, false)).toEqual(frame(s, 32));
    const mid = waveAt(s, 10.5 / (WAVES - 1), true);
    const a = frame(s, 10);
    const b = frame(s, 11);
    expect(diff(mid, a.map((v, i) => (v + b[i]) / 2))).toBeLessThan(1e-9);
  });
});
