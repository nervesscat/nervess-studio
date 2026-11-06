import { describe, expect, it } from "vitest";
import {
  bandPass, cascadeDb, compressorOut, freqToX, gainReduction, highPass, highShelf, lowPass, lowShelf, magnitudeDb, peaking, svfDb, xToFreq,
} from "./curves";

describe("curves", () => {
  it("log axis round-trips", () => {
    expect(freqToX(20)).toBeCloseTo(0);
    expect(freqToX(20_000)).toBeCloseTo(1);
    expect(xToFreq(freqToX(1234))).toBeCloseTo(1234, 6);
  });

  it("a bell reaches its gain at its frequency and is flat far away", () => {
    const f = peaking(1000, 1, 12);
    expect(magnitudeDb(f, 1000)).toBeCloseTo(12, 1);
    expect(Math.abs(magnitudeDb(f, 20))).toBeLessThan(0.2);
    expect(magnitudeDb(peaking(1000, 1, -6), 1000)).toBeCloseTo(-6, 1);
  });

  it("shelves reach their gain on their side", () => {
    expect(magnitudeDb(lowShelf(200, 0.71, 6), 20)).toBeCloseTo(6, 0);
    expect(Math.abs(magnitudeDb(lowShelf(200, 0.71, 6), 10_000))).toBeLessThan(0.2);
    expect(magnitudeDb(highShelf(5000, 0.71, -9), 20_000)).toBeCloseTo(-9, 0);
  });

  it("cuts are -3 dB at the corner and steeper when cascaded", () => {
    expect(magnitudeDb(highPass(100, Math.SQRT1_2), 100)).toBeCloseTo(-3, 0);
    expect(magnitudeDb(lowPass(5000, Math.SQRT1_2), 5000)).toBeCloseTo(-3, 0);
    const one = magnitudeDb(highPass(100, Math.SQRT1_2), 25);
    const two = cascadeDb([highPass(100, 0.5412), highPass(100, 1.3066)], [25])[0];
    expect(one).toBeLessThan(-20);
    expect(two).toBeLessThan(one - 15);
    expect(magnitudeDb(bandPass(1000, 2), 1000)).toBeCloseTo(0, 1);
  });

  it("the compressor curve: unity below, 1/ratio above, smooth through the knee", () => {
    expect(compressorOut(-30, -18, 4, 0)).toBe(-30);
    expect(compressorOut(-6, -18, 4, 0)).toBeCloseTo(-15);
    expect(gainReduction(-6, -18, 4, 0)).toBeCloseTo(9);
    // The knee meets both lines at its edges and sits between them inside.
    expect(compressorOut(-21, -18, 4, 6)).toBeCloseTo(-21);
    expect(compressorOut(-15, -18, 4, 6)).toBeCloseTo(-18 + 3 / 4);
    const mid = compressorOut(-18, -18, 4, 6);
    expect(mid).toBeLessThan(-18);
    expect(mid).toBeGreaterThan(-18 - 1);
    expect(gainReduction(-40, -18, 20, 12)).toBe(0);
  });

  it("the state-variable filter: low pass passes below, resonance peaks at the cutoff", () => {
    expect(svfDb("low", 50, 2000, 1.4)).toBeCloseTo(0, 1);
    expect(svfDb("low", 16_000, 2000, 1.4)).toBeLessThan(-30);
    expect(svfDb("low", 2000, 2000, 0.1)).toBeCloseTo(20, 0);
    expect(svfDb("high", 50, 2000, 1.4)).toBeLessThan(-50);
    expect(svfDb("band", 2000, 2000, 0.5)).toBeCloseTo(0, 5);
    expect(svfDb("notch", 2000, 2000, 0.5)).toBeLessThan(-100);
  });
});

describe("butterworth cuts", () => {
  it("6 dB/oct per order, -3 dB at the corner", async () => {
    const { butterworthCut, slopeOrder } = await import("./curves");
    for (const order of [1, 2, 3, 4]) {
      const s = butterworthCut("high", 1000, order);
      expect(cascadeDb(s, [1000])[0]).toBeCloseTo(-3, 0);
      // An octave per order lower than a decade below: ~6 dB × order per octave.
      const slope = cascadeDb(s, [62.5])[0] - cascadeDb(s, [125])[0];
      expect(slope).toBeCloseTo(-6 * order, 0);
    }
    expect(slopeOrder("18 dB/oct")).toBe(3);
    expect(slopeOrder("Off")).toBeNull();
  });
});
