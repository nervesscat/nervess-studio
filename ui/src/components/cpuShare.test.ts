import { describe, expect, it } from "vitest";
import { meterFrameOf } from "../api/client";
import { cpuShareBand, cpuShareText, liveCpu } from "./cpuShare";

const frame = meterFrameOf({
  tracks: { "1": [0.5, 0.5] },
  master: [0.4, 0.4],
  cpu: { devices: { "11": 0.031, "12": 0.27 }, tracks: { "1": 0.305 }, master: 0.004 },
});

describe("CPU readouts", () => {
  it("reads a device's, a track's and the master's share from the meter frame", () => {
    expect(liveCpu(frame, 0, 100, { device: 11 })).toBe(0.031);
    expect(liveCpu(frame, 0, 100, { track: 1 })).toBe(0.305);
    expect(liveCpu(frame, 0, 100, { track: "master" })).toBe(0.004);
    // Left out of the frame: too light to send.
    expect(liveCpu(frame, 0, 100, { device: 99 })).toBe(0);
  });
  it("shows nothing for a stale frame or one without CPU", () => {
    expect(liveCpu(frame, 0, 1000, { device: 11 })).toBeNull();
    expect(liveCpu(meterFrameOf({}), 0, 0, { device: 11 })).toBeNull();
    expect(liveCpu(null, 0, 0, { track: 1 })).toBeNull();
    expect(cpuShareText(null)).toBe("");
  });
  it("formats densely and flags the heavy ones", () => {
    expect(cpuShareText(0.031)).toBe("3.1%");
    expect(cpuShareText(0.0004)).toBe("0.0%");
    expect(cpuShareText(0.27)).toBe("27%");
    expect(cpuShareText(42)).toBe("999%");
    expect(cpuShareBand(0.031)).toBe("");
    expect(cpuShareBand(0.12)).toBe("warn");
    expect(cpuShareBand(0.27)).toBe("hot");
    expect(cpuShareBand(null)).toBe("");
  });
});
