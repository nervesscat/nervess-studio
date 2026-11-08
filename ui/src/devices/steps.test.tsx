import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfo, ParamInfo } from "../api/types";
import { DeviceViewStrip, viewFor } from "./index";
import { stepLayout } from "./steps";

const p = (id: string, name: string, group: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group, min: 0, max: 1, default: 0.5, unit: "normal", choices: [], ...extra,
});
const fx = (kind: string, params: ParamInfo[]): DeviceInfo => ({ kind, name: kind, role: "effect", category: "", description: "", params });

/** The trance gate's params as the studio describes them. */
const levels = [1, 0, 1, 1, 0, 1, 1, 0, 1, 1, 1, 0, 1, 0, 1, 1];
const TRANCE = fx("fx.trance_gate", [
  p("rate", "Rate", "", { unit: "choice", choices: ["1/4", "1/8", "1/16"], default: 2 }),
  p("length", "Steps", "", { min: 1, max: 16, default: 16, unit: "generic" }),
  p("gate", "Gate", "", { min: 0.05, max: 1, default: 0.6 }),
  ...levels.map((v, i) => p(`step${i + 1}`, `Step ${i + 1}`, "Steps", { default: v })),
]);
/** The filter sequencer's steps are offsets, not levels: no step view. */
const FILTER_SEQ = fx("fx.filter_seq", [
  p("steps", "Steps", "Sequence", { min: 1, max: 16, default: 16, unit: "generic" }),
  ...Array.from({ length: 16 }, (_, i) => p(`step_${i + 1}`, `Step ${i + 1}`, "Steps", { min: -4, max: 4, default: 0 })),
]);

describe("step layout", () => {
  it("finds the steps in order, and the length they play", () => {
    const l = stepLayout(TRANCE.params)!;
    expect(l.steps.map((s) => s.id)).toEqual(levels.map((_, i) => `step${i + 1}`));
    expect(l.length?.id).toBe("length");
  });

  it("draws nothing for steps that are not 0..1 levels", () => {
    expect(stepLayout(FILTER_SEQ.params)).toBeNull();
    expect(stepLayout([p("step1", "Step 1", "Steps")])).toBeNull();
  });
});

describe("step view", () => {
  it("is picked for the trance gate, not the filter sequencer", () => {
    expect(viewFor(TRANCE)?.name).toBe("steps");
    expect(viewFor(FILTER_SEQ)).toBeNull();
  });

  it("draws a bar per step, the steps past the length faint", () => {
    const html = renderToStaticMarkup(
      <DeviceViewStrip device={{ id: 1, kind: TRANCE.kind, name: TRANCE.name, params: {}, bypass: false } as never} info={TRANCE} value={(q) => q.default} setMany={() => {}} />,
    );
    expect(html.match(/class="dv-step-bar"/g)).toHaveLength(16);
    expect(html).toContain("16 of 16 steps");
    expect(html.match(/is-past/g) ?? []).toHaveLength(0);
  });

  it("fades the steps past a shorter pattern", () => {
    const short = fx("fx.trance_gate", TRANCE.params.map((q) => (q.id === "length" ? { ...q, default: 4 } : q)));
    const html = renderToStaticMarkup(
      <DeviceViewStrip device={{ id: 1, kind: short.kind, name: short.name, params: {}, bypass: false } as never} info={short} value={(q) => q.default} setMany={() => {}} />,
    );
    expect(html).toContain("4 of 16 steps");
    expect(html.match(/is-past/g)).toHaveLength(12);
  });
});
