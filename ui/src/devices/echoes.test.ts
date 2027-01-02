import { describe, expect, it } from "vitest";
import type { ParamInfo } from "../api/types";
import { delayLayout, delayTaps, divisionBeats, divisionMs, headsOf, nearestDivision, niceSpan, reverbDb, tapeTaps, timeEdit, timeMs, toDb } from "./echoes";

const DIVS = ["1/1", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.", "1/16T", "1/32", "1/64"];
const p = (id: string, extra: Partial<ParamInfo>): ParamInfo => ({ id, name: id, group: "", min: 0, max: 1, default: 0, unit: "normal", choices: [], ...extra });

describe("echoes", () => {
  it("divisions in beats and ms, as fx.delay counts them", () => {
    expect(DIVS.map((d) => divisionBeats(d))).toEqual([4, 2, 3, 4 / 3, 1, 1.5, 2 / 3, 0.5, 0.75, 1 / 3, 0.25, 0.375, 1 / 6, 0.125, 0.0625].map((b) => expect.closeTo(b, 9)));
    expect(divisionMs("1/8.", 120)).toBeCloseTo(375);
    expect(nearestDivision(DIVS, 500, 120)).toBe(4);
    expect(nearestDivision(DIVS, 380, 120)).toBe(8);
  });

  it("synced time reads and writes the division", () => {
    const time = p("time", { unit: "ms", min: 1, max: 4000 });
    const sync = p("sync", { unit: "toggle" });
    const div = p("division", { unit: "choice", choices: DIVS });
    const vals: Record<string, number> = { time: 100, sync: 1, division: 7 };
    const v = (q: ParamInfo) => vals[q.id];
    expect(timeMs(time, v, 120, sync, div)).toBeCloseTo(250);
    expect(timeEdit(1000, time, v, 120, sync, div)).toEqual({ division: 1 });
    vals.sync = 0;
    expect(timeMs(time, v, 120, sync, div)).toBe(100);
    expect(timeEdit(9000, time, v, 120, sync, div)).toEqual({ time: 4000 });
  });

  it("a tape's heads each repeat what the tape holds at their distance", () => {
    expect(headsOf("1+2+3")).toEqual([1, 2, 3]);
    expect(headsOf("Ping-Pong")).toBeNull();
    // Head 2 alone: the first echo comes after two lengths, then every two.
    const two = tapeTaps([2], 100, 0.5, 1, 650).filter((t) => t.side === "L");
    expect(two.map((t) => t.ms)).toEqual([200, 400, 600]);
    expect(two.map((t) => t.gain)).toEqual([1, 0.5, 0.25]);
    // Heads 1 and 2: an echo at every length, the first head to the left, the second to the right.
    const both = tapeTaps([1, 2], 100, 0, 1, 1000);
    expect(both.map((t) => t.ms)).toEqual([100, 100, 200, 200]);
    expect(both[0].gain).toBeGreaterThan(both[1].gain);
    expect(both[3].gain).toBeGreaterThan(both[2].gain);
  });

  it("finds a tape echo's heads, and no echo in a flanger's Min Delay", () => {
    const fb = p("feedback", {});
    const tape = [p("mode", { unit: "choice", choices: ["1", "2+3"] }), p("time", { unit: "ms" }), fb];
    expect(delayLayout(tape)?.heads?.id).toBe("mode");
    expect(delayLayout([p("mode", { unit: "choice", choices: ["Stereo", "Ping-Pong"] }), p("time", { unit: "ms" }), fb])?.heads).toBeUndefined();
    expect(delayLayout([p("min_delay", { name: "Min Delay", unit: "ms" }), fb])).toBeNull();
  });

  it("stereo taps on both lines, R offset shifts the right one, feedback lowers each repeat", () => {
    const taps = delayTaps("stereo", 100, 0.5, 0.5, 400);
    expect(taps.filter((t) => t.side === "L").map((t) => t.ms)).toEqual([100, 200, 300, 400]);
    expect(taps.filter((t) => t.side === "R").map((t) => t.ms)).toEqual([150, 300]);
    expect(taps.filter((t) => t.side === "L").map((t) => toDb(t.gain))).toEqual([0, -6.0206, -12.0412, -18.0618].map((d) => expect.closeTo(d, 3)));
    expect(delayTaps("stereo", 100, 0, 0, 1000)).toHaveLength(2);
  });

  it("ping-pong alternates sides, mono stays centred", () => {
    const pp = delayTaps("pingpong", 100, 0, 0.5, 450);
    expect(pp.map((t) => [t.side, t.ms])).toEqual([["L", 100], ["R", 200], ["L", 300], ["R", 400]]);
    expect(pp[3].gain).toBeCloseTo(0.125);
    expect(delayTaps("mono", 100, 0.3, 0.5, 300).map((t) => t.side)).toEqual(["C", "C", "C"]);
  });

  it("the reverb tail: silent through the predelay, -60 dB at the decay time", () => {
    expect(reverbDb(10, 20, 2)).toBe(-Infinity);
    expect(reverbDb(20, 20, 2)).toBeCloseTo(0);
    expect(reverbDb(2020, 20, 2)).toBeCloseTo(-60);
    expect(reverbDb(1020, 20, 2)).toBeCloseTo(-30);
    expect(niceSpan(2300)).toBe(5000);
    expect(niceSpan(100)).toBe(100);
  });
});
