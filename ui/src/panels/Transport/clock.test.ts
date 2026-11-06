import { describe, expect, it } from "vitest";
import { beatsToSeconds, formatClockAt, parseClock, secondsToBeats, tempoAt } from "./clock";

// 120 BPM, then 60 from beat 8: beat 8 is 4 s in, beat 12 is 8 s in.
const map = [{ beat: 8, bpm: 60 }];

describe("transport clock", () => {
  it("follows the tempo map", () => {
    expect(beatsToSeconds(4, 120)).toBe(2);
    expect(beatsToSeconds(8, 120, map)).toBe(4);
    expect(beatsToSeconds(12, 120, map)).toBe(8);
    expect(formatClockAt(12, 120, map)).toBe("0:08.00");
    expect(formatClockAt(12, 120)).toBe("0:06.00");
  });
  it("goes back from seconds to beats", () => {
    for (const b of [0, 3, 8, 12.5, 100]) expect(secondsToBeats(beatsToSeconds(b, 120, map), 120, map)).toBeCloseTo(b, 9);
  });
  it("knows the tempo at a beat", () => {
    expect(tempoAt(7.9, 120, map)).toBe(120);
    expect(tempoAt(8, 120, map)).toBe(60);
  });
  it("parses typed clock times, and leaves bar positions alone", () => {
    expect(parseClock("83.5s")).toBe(83.5);
    expect(parseClock("1:23.5s")).toBe(83.5);
    expect(parseClock("1m23s")).toBe(83);
    expect(parseClock("1m 5")).toBe(65);
    expect(parseClock("1:75s")).toBeNull();
    expect(parseClock("5:1:000")).toBeNull();
    expect(parseClock("5")).toBeNull();
  });
});
