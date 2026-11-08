import { describe, expect, it } from "vitest";
import { beatsPerBar, formatPosition, parsePosition, playheadAt, snapStep, snapTo } from "./time";
import { dragSize } from "../layout/sizes";

describe("time", () => {
  it("knows bar lengths", () => {
    expect(beatsPerBar([4, 4])).toBe(4);
    expect(beatsPerBar([6, 8])).toBe(3);
    expect(snapStep("bar", [3, 4])).toBe(3);
    expect(snapStep("1/4", [4, 4])).toBe(0.25);
    expect(snapStep("beat", [6, 8])).toBe(0.5);
    expect(snapStep("none")).toBe(0);
    expect(snapStep("auto", [4, 4], 100)).toBe(0.125);
    expect(snapStep("auto", [4, 4], 20)).toBe(1);
    expect(snapStep("auto", [4, 4], 1)).toBe(16);
    expect(snapStep("auto", [4, 4])).toBe(1);
  });
  it("snaps without float noise", () => {
    expect(snapTo(1.3, 0.25)).toBe(1.25);
    expect(snapTo(1.3, 1 / 3)).toBe(1.333333);
    expect(snapTo(2.9999999, 1, "floor")).toBe(3);
    expect(snapTo(1.37, 0)).toBe(1.37);
  });
  it("formats and parses bars:beats:ticks", () => {
    expect(formatPosition(0)).toBe("1:1:000");
    expect(formatPosition(5.5)).toBe("2:2:048");
    expect(parsePosition("2:2:48")).toBe(5.5);
    expect(parsePosition("3")).toBe(8);
    expect(parsePosition("0:1")).toBeNull();
    expect(parsePosition("x")).toBeNull();
    expect(parsePosition(formatPosition(13.25, [3, 4]), [3, 4])).toBe(13.25);
  });
  it("extrapolates the playhead and wraps in the loop", () => {
    const r = { playing: true, position_beats: 2, at: 0 };
    expect(playheadAt(r, 1000, 120)).toBe(4);
    expect(playheadAt(r, 1000, 120, [0, 3])).toBe(1);
    expect(playheadAt({ ...r, playing: false }, 1000, 120)).toBe(2);
  });
});

describe("pane sizes", () => {
  it("clamps to limits and room", () => {
    const lim = { min: 100, max: 400 };
    expect(dragSize(200, 50, 1, lim)).toBe(250);
    expect(dragSize(200, 50, -1, lim)).toBe(150);
    expect(dragSize(200, 900, 1, lim)).toBe(400);
    expect(dragSize(200, 900, 1, lim, 300)).toBe(300);
    expect(dragSize(200, -900, 1, lim)).toBe(100);
  });
});
