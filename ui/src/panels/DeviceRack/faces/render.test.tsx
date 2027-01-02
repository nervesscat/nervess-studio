import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfo, ParamInfo } from "../../../api/types";
import { DeviceFace, type FaceProps } from "./index";

const p = (id: string, name: string, group: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group, min: 0, max: 1, default: 0.5, unit: "normal", choices: [], ...extra,
});

const op = (n: number) => [
  p(`op${n}_ratio`, "Ratio", `Op ${n}`, { min: 0.5, max: 16, unit: "ratio" }),
  p(`op${n}_level`, "Level", `Op ${n}`),
  p(`op${n}_attack`, "Attack", `Op ${n}`, { max: 10, unit: "seconds" }),
  p(`op${n}_decay`, "Decay", `Op ${n}`, { max: 20, unit: "seconds" }),
  p(`op${n}_sustain`, "Sustain", `Op ${n}`),
  p(`op${n}_release`, "Release", `Op ${n}`, { max: 20, unit: "seconds" }),
];

const render = (info: DeviceInfo, control?: FaceProps["control"]) =>
  renderToStaticMarkup(
    <DeviceFace control={control} device={{ id: 1, kind: info.kind, name: info.name, params: {}, enabled: true } as never} info={info} value={(q) => q.default} set={() => {}} setMany={() => {}} />,
  );

describe("faces render", () => {
  it("FM: a diagram with every operator and an envelope per operator", () => {
    const info: DeviceInfo = {
      kind: "synth.fm4", name: "FM4", role: "instrument", category: "FM", description: "",
      params: [...[1, 2, 3, 4].flatMap(op), p("algorithm", "Algorithm", "Global", { unit: "choice", choices: ["1: 4>3>2>1", "2: 4>3 + 2>1"], max: 1, default: 1 }), p("feedback", "Feedback", "Global")],
    };
    const html = render(info);
    expect(html.match(/class="fx-algo-op/g)).toHaveLength(4);
    expect(html.match(/class="fx-env"/g)).toHaveLength(4);
    expect(html).toContain("fx-algo-fb");
    expect(html.match(/is-carrier/g)?.length).toBeGreaterThanOrEqual(2);
  });

  it("panel: one section per group, sliders and a drawn envelope", () => {
    const info: DeviceInfo = {
      kind: "synth.poly", name: "Poly", role: "instrument", category: "Analog", description: "",
      params: [
        p("range", "Range", "DCO", { unit: "choice", choices: ["16'", "8'", "4'"], max: 2 }),
        p("cutoff", "Freq", "VCF", { min: 20, max: 20000, unit: "hz" }),
        p("attack", "A", "ENV", { min: 0.001, max: 3, unit: "seconds" }),
        p("decay", "D", "ENV", { min: 0.002, max: 12, unit: "seconds" }),
        p("sustain", "S", "ENV"),
        p("release", "R", "ENV", { min: 0.002, max: 12, unit: "seconds" }),
        p("saw", "Saw", "DCO", { unit: "toggle" }),
      ],
    };
    const html = render(info);
    expect(html).toContain("theme-juno");
    expect(html.match(/class="fx-panel-section"/g)).toHaveLength(3);
    expect(html.match(/role="slider"/g)?.length).toBeGreaterThanOrEqual(5);
    expect(html).toContain('role="radiogroup"');
    expect(html.match(/class="fx-env"/g)).toHaveLength(1);
  });

  it("panel: every control goes through the rack's own, which follows and writes automation", () => {
    const info: DeviceInfo = {
      kind: "synth.poly", name: "Poly", role: "instrument", category: "Analog", description: "",
      params: [p("range", "Range", "DCO", { unit: "choice", choices: ["16'", "8'"], max: 1 }), p("cutoff", "Freq", "VCF"), p("saw", "Saw", "DCO", { unit: "toggle" })],
    };
    const seen: string[] = [];
    const html = render(info, (q, _size, draw) => {
      seen.push(q.id);
      return draw!({ param: q, value: 1, automated: true, title: `${q.name}: automated`, onCommit: () => {} });
    });
    expect(seen.sort()).toEqual(["cutoff", "range", "saw"]);
    expect(html.match(/is-automated/g)).toHaveLength(3);
    expect(html).toContain('aria-valuenow="1"');
  });
});
