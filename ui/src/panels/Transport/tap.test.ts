import { describe, expect, it } from "vitest";
import { parseTempo, parseTimeSig, pushTap, tapBpm } from "./tap";

describe("transport helpers", () => {
  it("taps a tempo and restarts after a pause", () => {
    let taps: number[] = [];
    for (const t of [0, 500, 1000, 1500]) taps = pushTap(taps, t);
    expect(tapBpm(taps)).toBe(120);
    taps = pushTap(taps, 9000);
    expect(taps).toEqual([9000]);
    expect(tapBpm(taps)).toBeNull();
  });
  it("parses tempo and time signatures", () => {
    expect(parseTempo("128.5 bpm")).toBe(128.5);
    expect(parseTempo("5")).toBeNull();
    expect(parseTimeSig("7/8")).toEqual([7, 8]);
    expect(parseTimeSig("4/5")).toBeNull();
  });
});
