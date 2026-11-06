import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Knob, Slider } from "../../components";
import type { DeviceTaste } from "../ActionLog/taste";
import { usualValues } from "./usual";

describe("usual values", () => {
  it("only params with enough kept devices behind them count", () => {
    const t = {
      kind: "fx.delay",
      params: {
        mix: { settled: { count: 3, min: 0.1, max: 0.4, median: 0.25, mean: 0.25 }, human_tweaks: 2 },
        time: { settled: { count: 1, min: 0.3, max: 0.3, median: 0.3, mean: 0.3 }, human_tweaks: 0 },
        fb: { settled: null, human_tweaks: 0 },
      },
    } as unknown as DeviceTaste;
    expect(usualValues(t)).toEqual({ mix: 0.25 });
    expect(usualValues(undefined)).toEqual({});
  });

  it("knobs and sliders draw a tick and say so in their tooltip", () => {
    const k = renderToStaticMarkup(<Knob value={0.5} min={0} max={1} default={0.5} unit="normal" label="Mix" usual={0.25} onCommit={() => {}} />);
    expect(k).toContain("w-knob-usual");
    expect(k).toContain("you usually: 25%");
    const plain = renderToStaticMarkup(<Knob value={0.5} min={0} max={1} default={0.5} unit="normal" label="Mix" onCommit={() => {}} />);
    expect(plain).not.toContain("w-knob-usual");
    const s = renderToStaticMarkup(<Slider value={0.5} min={0} max={1} default={0.5} unit="normal" label="Mix" usual={0.8} onCommit={() => {}} />);
    expect(s).toContain("w-slider-usual");
  });
});
