import { describe, expect, it } from "vitest";
import type { ParamInfo } from "../api/types";
import { filterCurves, filterLayout } from "./filters";

const p = (id: string, name: string, group: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group, min: 0, max: 1, default: 0, unit: "normal", choices: [], ...extra,
});
const hz = (id: string, name: string, group: string) => p(id, name, group, { min: 20, max: 20_000, default: 2000, unit: "hz" });
const choice = (id: string, name: string, group: string, choices: string[]) => p(id, name, group, { unit: "choice", choices, max: choices.length - 1 });
const MODES = ["Low Pass", "High Pass", "Band Pass", "Notch", "Peak"];

/** The curves at `freqs` with `values` over the defaults. */
const curves = (params: ParamInfo[], values: Record<string, number>, freqs: number[]) =>
  filterCurves(filterLayout(params)!, (q) => values[q.id] ?? q.default, freqs);

describe("a single filter", () => {
  const FILTER = [choice("mode", "Mode", "Filter", MODES), choice("slope", "Slope", "Filter", ["12 dB", "24 dB"]), hz("cutoff", "Cutoff", "Filter"), p("resonance", "Resonance", "Filter")];
  const at = (mode: number, f: number, over = {}) => curves(FILTER, { mode, ...over }, [f])[0][0];

  it("passes its side and stops the other", () => {
    expect(at(0, 50)).toBeCloseTo(0, 1);
    expect(at(0, 16_000)).toBeLessThan(-30);
    expect(at(0, 16_000, { slope: 1 })).toBeLessThan(at(0, 16_000) - 30);
    expect(at(1, 50)).toBeLessThan(-50);
    expect(at(2, 2000)).toBeCloseTo(0, 5);
    expect(at(3, 2000)).toBeLessThan(-100);
  });

  it("resonance lifts the cutoff and turns the rest down", () => {
    expect(at(0, 2000, { resonance: 0.95 })).toBeGreaterThan(10);
    expect(at(0, 50, { resonance: 0.8 })).toBeCloseTo(20 * Math.log10(0.6), 1);
  });
});

describe("a ladder", () => {
  const LADDER = [choice("mode", "Mode", "Filter", ["LP 24", "LP 18", "LP 12", "LP 6", "HP 12", "HP 24", "BP 12", "BP 24"]), hz("cutoff", "Cutoff", "Filter"), p("resonance", "Resonance", "Filter"), p("bass", "Bass Comp", "Filter")];
  const octave = (mode: number, lo: number) => {
    const [a, b] = curves(LADDER, { mode }, [lo, lo * 2])[0];
    return b - a;
  };

  it("each mode is drawn with its side and its slope", () => {
    expect([0, 1, 2, 3].map((m) => Math.round(octave(m, 8000) / 6))).toEqual([-4, -3, -2, -1]);
    expect([4, 5].map((m) => Math.round(octave(m, 120) / 6))).toEqual([2, 4]);
    for (const m of [6, 7]) expect(octave(m, 200)).toBeGreaterThan(5);
  });
});

describe("two filters in one device", () => {
  const DUAL = [
    choice("routing", "Routing", "Routing", ["Serial", "Parallel", "Split L/R", "Split M/S"]),
    ...["A", "B"].flatMap((f) => [choice(`${f}_mode`, "Mode", `Filter ${f}`, MODES), hz(`${f}_cutoff`, "Cutoff", `Filter ${f}`), p(`${f}_res`, "Resonance", `Filter ${f}`)]),
  ];
  const BAND = { A_mode: 0, A_cutoff: 4000, B_mode: 1, B_cutoff: 400 };

  it("in series they make one curve, split they make two", () => {
    expect(filterLayout(DUAL)!.parts.map((f) => f.label)).toEqual(["A", "B"]);
    const [one, ...more] = curves(DUAL, BAND, [40, 1200, 16_000]);
    expect(more).toHaveLength(0);
    expect(one[0]).toBeLessThan(-30);
    expect(one[1]).toBeGreaterThan(-3);
    expect(one[2]).toBeLessThan(-20);
    const split = curves(DUAL, { ...BAND, routing: 2 }, [40]);
    expect(split).toHaveLength(2);
    expect(split[0][0]).toBeCloseTo(0, 1);
    expect(split[1][0]).toBeLessThan(-30);
  });

  it("an MS-20's high pass is there beside its low pass", () => {
    const ms20 = [hz("hp_cutoff", "HP Cutoff", "Filter"), p("hp_peak", "HP Peak", "Filter"), hz("lp_cutoff", "LP Cutoff", "Filter"), p("lp_peak", "LP Peak", "Filter")];
    expect(filterLayout(ms20)!.parts.map((f) => f.label)).toEqual(["HP", "LP"]);
    const [one] = curves(ms20, { hp_cutoff: 400, lp_cutoff: 4000 }, [40, 1200, 16_000]);
    expect(one[0]).toBeLessThan(-30);
    expect(one[1]).toBeGreaterThan(-3);
    expect(one[2]).toBeLessThan(-20);
  });
});
