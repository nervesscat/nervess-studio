import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfo, ParamInfo } from "../api/types";
import { cascadeDb } from "./curves";
import { DeviceViewStrip, viewFor, viewsFor } from "./index";
import { bandSections, compLayout, compOut, eqLayout, makeupDb } from "./layouts";

const p = (id: string, name: string, group: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group, min: 0, max: 1, default: 0.5, unit: "normal", choices: [], ...extra,
});
const fx = (kind: string, params: ParamInfo[]): DeviceInfo => ({ kind, name: kind, role: "effect", category: "", description: "", params });

const band = (n: number, hz: number) => [
  p(`b${n}_freq`, "Freq", `Band ${n}`, { min: 20, max: 20_000, default: hz, unit: "hz" }),
  p(`b${n}_gain`, "Gain", `Band ${n}`, { min: -18, max: 18, default: 0, unit: "db" }),
  p(`b${n}_q`, "Q", `Band ${n}`, { min: 0.1, max: 10, default: 1, unit: "generic" }),
];
const EQ = fx("fx.eq", [
  p("lc_on", "Low Cut", "Low Cut", { unit: "toggle", default: 0 }),
  p("lc_freq", "Freq", "Low Cut", { min: 20, max: 1000, default: 80, unit: "hz" }),
  p("lc_slope", "Slope", "Low Cut", { unit: "choice", choices: ["12 dB/oct", "24 dB/oct"], default: 0 }),
  ...band(1, 100), ...band(2, 400), ...band(3, 2500), ...band(4, 8000),
  p("output", "Output", "Output", { min: -18, max: 18, default: 0, unit: "db" }),
]);
const COMP = fx("fx.compressor", [
  p("threshold", "Threshold", "Compressor", { min: -60, max: 0, default: -18, unit: "db" }),
  p("ratio", "Ratio", "Compressor", { min: 1, max: 20, default: 4, unit: "ratio" }),
  p("knee", "Knee", "Compressor", { min: 0, max: 24, default: 6, unit: "db" }),
]);
const FILTER = fx("fx.filter", [
  p("mode", "Mode", "Filter", { unit: "choice", choices: ["Low Pass", "High Pass"], default: 0 }),
  p("cutoff", "Cutoff", "Filter", { min: 20, max: 20_000, default: 2000, unit: "hz" }),
  p("resonance", "Resonance", "Filter", { default: 0.3 }),
]);

const render = (info: DeviceInfo) =>
  renderToStaticMarkup(<DeviceViewStrip device={{ id: 1, kind: info.kind, name: info.name, params: {}, bypass: false } as never} info={info} value={(q) => q.default} setMany={() => {}} />);

describe("device views", () => {
  it("picks a view by what the params describe", () => {
    expect(viewFor(EQ)?.name).toBe("eq");
    expect(viewFor(COMP)?.name).toBe("compressor");
    expect(viewFor(FILTER)?.name).toBe("filter");
    expect(viewFor({ ...FILTER, role: "instrument" })).toBeNull();
    expect(viewFor(fx("fx.utility", [p("gain", "Gain", "", { unit: "db" })]))).toBeNull();
    expect(viewFor(EQ, undefined, { "fx.eq": "none" })).toBeNull();
    const band = (b: string) => [
      p(`${b}_threshold`, "Threshold", b, { min: -60, max: 0, unit: "db" }),
      p(`${b}_ratio`, "Ratio", b, { min: 1, max: 20, unit: "ratio" }),
    ];
    // No single transfer curve: only the live meter.
    expect(viewFor(fx("fx.multiband", [...band("lo"), ...band("hi")]))?.name).toBe("dynamics");
  });

  it("EQ: a handle per band and cut, a flat curve at defaults, cuts off until switched on", () => {
    const html = render(EQ);
    expect(html.match(/class="dv-handle/g)).toHaveLength(5);
    expect(html).toContain("is-off");
    const eq = eqLayout(EQ.params)!;
    expect(eq.bands.filter((b) => b.kind === "band")).toHaveLength(4);
    expect(bandSections(eq.bands[0], (q) => q.default, -1)).toHaveLength(0);
    expect(bandSections(eq.bands[0], (q) => (q.id === "lc_on" ? 1 : q.id === "lc_slope" ? 1 : q.default), -1)).toHaveLength(2);
  });

  it("EQ: a band is drawn as its type says, not at all while off, and with the EQ's gain scale", () => {
    const TYPES = ["Bell", "Low Shelf", "High Shelf", "Low Cut", "High Cut", "Notch", "Band Pass", "Tilt"];
    const pro = eqLayout([1, 2].flatMap((n) => [
      p(`b${n}_on`, "On", `Band ${n}`, { unit: "toggle", default: 0 }),
      p(`b${n}_type`, "Type", `Band ${n}`, { unit: "choice", choices: TYPES, max: 7, default: 0 }),
      ...band(n, 1000),
      p(`b${n}_slope`, "Slope", `Band ${n}`, { unit: "choice", choices: ["12 dB/oct", "24 dB/oct", "48 dB/oct"], max: 2, default: 2 }),
    ]).concat(p("gain_scale", "Gain Scale", "Output", { max: 2, default: 1 })))!;
    const at = (type: string, hz: number, on = 1, scale = 1) =>
      cascadeDb(bandSections(pro.bands[0], (q) => ({ b1_on: on, b1_type: TYPES.indexOf(type), b1_gain: 6 })[q.id] ?? q.default, 0, scale), [hz])[0];
    expect(at("Bell", 1000, 0)).toBe(0);
    expect(at("Bell", 1000)).toBeCloseTo(6, 1);
    expect(at("Bell", 1000, 1, 0.5)).toBeCloseTo(3, 1);
    expect(at("Low Shelf", 30)).toBeCloseTo(6, 0);
    expect(at("High Shelf", 30)).toBeCloseTo(0, 0);
    // 48 dB an octave.
    expect(at("Low Cut", 250) - at("Low Cut", 125)).toBeCloseTo(48, 0);
    expect(at("High Cut", 100)).toBeCloseTo(0, 1);
    expect(at("Notch", 1000)).toBeLessThan(-60);
    expect(at("Band Pass", 1000)).toBeCloseTo(0, 1);
    expect([at("Tilt", 30), at("Tilt", 15_000)].map(Math.round)).toEqual([-3, 3]);
    expect(pro.scale?.id).toBe("gain_scale");
  });

  it("compressor: a transfer curve with its threshold handle and gain reduction rows", () => {
    const html = render(COMP);
    expect(html).toContain("dv-comp");
    expect(html.match(/class="dv-gr-row"/g)).toHaveLength(3);
    expect(html).toContain("dv-knee");
    // -6 dBFS into -18 dB at 4:1 with a 6 dB knee: 9 dB down.
    expect(html).toContain("-9.0");
  });

  it("an expander works below its threshold, up to its range; auto makeup lifts a compressor's curve", () => {
    const e = compLayout([...COMP.params, p("range", "Range", "Expander", { max: 60, default: 12, unit: "db" }), p("mode", "Mode", "Expander", { unit: "choice", choices: ["Downward", "Upward"], default: 0 })])!;
    const at = (v: Record<string, number>) => (q: ParamInfo) => ({ threshold: -40, ratio: 2, knee: 0, ...v })[q.id] ?? q.default;
    expect(compOut(e, at({}), -20)).toBe(-20);
    expect(compOut(e, at({}), -50)).toBeCloseTo(-60);
    expect(compOut(e, at({}), -58)).toBeCloseTo(-70);
    expect(compOut(e, at({ mode: 1 }), -50)).toBeCloseTo(-45);
    const auto = compLayout([...COMP.params, p("auto_makeup", "Auto Makeup", "Output", { unit: "toggle", default: 1 })])!;
    // 4:1 over -18 dB takes 13.5 dB from a full-scale signal.
    expect(makeupDb(auto, (q) => (q.id === "knee" ? 0 : q.default))).toBeCloseTo(6.75);
    expect(makeupDb(compLayout(COMP.params)!, (q) => q.default)).toBe(0);
  });

  it("filter: a response curve with a cutoff handle", () => {
    const html = render(FILTER);
    expect(html).toContain("dv-filter");
    expect(html.match(/class="dv-handle/g)).toHaveLength(1);
    expect(html).toContain("Cutoff 2");
  });
});

describe("console-style EQ", () => {
  const STRIP = fx("fx.channel_strip", [
    p("hpf", "High-Pass", "Filters", { min: 20, max: 500, default: 20, unit: "hz" }),
    p("hpf_slope", "HPF Slope", "Filters", { unit: "choice", choices: ["12 dB/oct", "18 dB/oct"], default: 1 }),
    p("lpf", "Low-Pass", "Filters", { min: 1500, max: 22_000, default: 22_000, unit: "hz" }),
    p("lf_gain", "LF Gain", "EQ", { min: -15, max: 15, default: 0, unit: "db" }),
    p("lf_freq", "LF Freq", "EQ", { min: 30, max: 450, default: 100, unit: "hz" }),
    p("lf_bell", "LF Bell", "EQ", { unit: "toggle", default: 0 }),
    p("lmf_gain", "LMF Gain", "EQ", { min: -18, max: 18, default: 0, unit: "db" }),
    p("lmf_freq", "LMF Freq", "EQ", { min: 200, max: 2500, default: 600, unit: "hz" }),
    p("lmf_q", "LMF Q", "EQ", { min: 0.3, max: 4, default: 1, unit: "generic" }),
    p("comp_threshold", "Threshold", "Dynamics", { min: -40, max: 10, default: 10, unit: "db" }),
    p("comp_ratio", "Ratio", "Dynamics", { min: 1, max: 20, default: 4, unit: "ratio" }),
  ]);

  it("finds prefixed bands and named cuts, and shows the EQ and the dynamics together", () => {
    const eq = eqLayout(STRIP.params)!;
    expect(eq.bands.map((b) => b.key).sort()).toEqual(["hc", "lc", "lf", "lmf"]);
    const lc = eq.bands.find((b) => b.key === "lc")!;
    // 18 dB/oct: a one-pole and a biquad.
    expect(bandSections(lc, (q) => q.default, -1)).toHaveLength(2);
    const lf = eq.bands.find((b) => b.key === "lf")!;
    const at = (bell: number) => (q: ParamInfo) => (q.id === "lf_gain" ? 6 : q.id === "lf_bell" ? bell : q.default);
    // Bell off: a shelf, still lifting far below; bell on: a peak that comes back down.
    const low = (bell: number) => cascadeDb(bandSections(lf, at(bell), 0), [25])[0];
    expect(low(0)).toBeGreaterThan(5);
    expect(low(1)).toBeLessThan(3);
    expect(viewsFor(STRIP).map((v) => v.name)).toEqual(["eq", "compressor"]);
    expect(render(STRIP)).toContain("dv-comp");
  });
});

describe("dynamics meter", () => {
  it("limiters and gates get the live meter; compressors keep their curve", () => {
    const limiter = fx("fx.limiter", [p("ceiling", "Ceiling", "Limiter", { min: -12, max: 0, unit: "db" })]);
    const gate = fx("fx.gate", [p("threshold", "Threshold", "Gate", { min: -80, max: 0, unit: "db" })]);
    expect(viewFor(limiter)?.name).toBe("dynamics");
    expect(viewFor(gate)?.name).toBe("dynamics");
    expect(viewFor(COMP)?.name).toBe("compressor");
    expect(render(limiter)).toContain("dv-gr-live");
    const opto = fx("fx.opto", [p("peak_reduction", "Peak Reduction", "Leveler", { max: 100, unit: "generic" })]);
    expect(viewFor(opto)?.name).toBe("dynamics");
    const gatedVerb = fx("fx.gated_verb", [p("decay", "Decay", "Reverb", { min: 0.1, max: 10, unit: "seconds" }), p("threshold", "Threshold", "Gate", { min: -60, max: 0, unit: "db" })]);
    expect(viewsFor(gatedVerb).map((v) => v.name)).toEqual(["reverb"]);
    expect(viewFor(fx("fx.utility", [p("reduction", "Noise Reduction", "", { unit: "generic" })]))).toBeNull();
  });
});
