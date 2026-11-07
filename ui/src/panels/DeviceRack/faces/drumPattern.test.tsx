import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfo, ParamInfo } from "../../../api/types";
import { padSteps, patternLength, setLength, setStep, stepValue, toggled } from "./drumPattern";
import { DeviceFace, faceFor } from "./index";
import { PatternGrid } from "./PatternGrid";
import { samplerPads } from "./pads";

const TEXT = "length=16 swing=56; 1:x...x...x...x...; 3:....X.......X...; 7%:..5.; # hats\n7:x.x.x.x.x.x.x.x5";

describe("drum machine patterns", () => {
  it("reads pad lines, spaces and bars ignored, and the length", () => {
    expect(padSteps(TEXT, 1)).toBe("x...x...x...x...");
    expect(padSteps("p2:x... |x...", 2)).toBe("x...x...");
    expect(padSteps(TEXT, 2)).toBe("");
    expect(patternLength(TEXT)).toBe(16);
    expect(patternLength("1:x.x.x.x.x.x.x.x.x.x.x.x.")).toBe(24);
    expect(patternLength("")).toBe(16);
    expect(patternLength("length=99")).toBe(64);
  });

  it("a step edit rewrites that pad's line only", () => {
    const next = setStep(TEXT, 1, 2, "x");
    expect(padSteps(next, 1)).toBe("x.x.x...x...x...");
    expect(next.split("\n")).toEqual(["length=16 swing=56", "1:x.x. x... x... x...", "3:....X.......X...", "7%:..5.", "# hats", "7:x.x.x.x.x.x.x.x5"]);
  });

  it("a new pad line goes in pad order, padded to the length; an emptied one goes", () => {
    const next = setStep(TEXT, 2, 0, "X");
    expect(next.split("\n").slice(1, 4)).toEqual(["1:x...x...x...x...", "2:X... .... .... ....", "3:....X.......X..."]);
    expect(padSteps(setStep("3:x...", 3, 0, "."), 3)).toBe("");
    expect(setStep("", 5, 3, "x", 8)).toBe("5:...x ....");
  });

  it("clicks toggle hits; Shift makes an accent", () => {
    expect(toggled(".", false)).toBe("x");
    expect(toggled("x", false)).toBe(".");
    expect(toggled("5", false)).toBe(".");
    expect(toggled(".", true)).toBe("X");
    expect(toggled("x", true)).toBe("X");
    expect(toggled("X", true)).toBe(".");
    expect([".", "x", "X", "f", "F", "5", undefined].map(stepValue)).toEqual([0, 1, 2, 1, 2, 0.5, 0]);
  });

  it("sets the length on the settings line or a new one", () => {
    expect(setLength(TEXT, 32).split("\n")[0]).toBe("length=32 swing=56");
    expect(setLength("1:x...", 8)).toBe("length=8\n1:x...");
    expect(setLength("swing=60;1:x", 12)).toBe("length=12 swing=60\n1:x");
  });
});

const p = (id: string, name: string, group: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group, min: 0, max: 1, default: 0, unit: "normal", choices: [], ...extra,
});
const params = [
  ...Array.from({ length: 16 }, (_, i) => [
    p(`p${i + 1}_source`, "Source", `Pad ${i + 1}`, { unit: "choice", choices: ["Kick", "Snare"], max: 1, default: i % 2 }),
    p(`p${i + 1}_level`, "Level", `Pad ${i + 1}`, { min: -48, max: 12, unit: "db" }),
  ]).flat(),
  p("pattern", "Pattern", "Sequencer", { unit: "choice", choices: ["A", "B", "C"], max: 2 }),
];
const info: DeviceInfo = { kind: "synth.drummachine", name: "Drum Machine", role: "instrument", category: "Drums", description: "", params };

describe("drum machine face", () => {
  it("gets the pad face with a pattern tab; pads are named by their source", () => {
    const f = faceFor(info);
    expect(f?.face).toBe("pads");
    expect(f?.sequencer).toEqual({ param: "pattern", data: "pattern." });
    const html = renderToStaticMarkup(
      <DeviceFace device={{ id: 1, kind: info.kind, name: "DM", params: {}, data: {} } as never} info={info} value={(q) => q.default} set={() => {}} setMany={() => {}} />,
    );
    expect(html).toContain(">Pattern<");
    expect(html).toContain("Snare");
  });

  it("the pattern grid draws the shown pattern's hits", () => {
    const html = renderToStaticMarkup(
      <PatternGrid
        device={{ id: 1, kind: info.kind, name: "DM", params: {}, data: { "pattern.A": "1:x...X..." } } as never}
        info={info}
        value={(q) => q.default}
        set={() => {}}
        pads={samplerPads(params)}
        sequencer={{ param: "pattern", data: "pattern." }}
      />,
    );
    expect(html.match(/class="fx-step is-on/g)).toHaveLength(2);
    expect(html.match(/is-accent/g)).toHaveLength(1);
    expect(html).toContain('aria-label="Drum Machine pattern A"');
  });
});
