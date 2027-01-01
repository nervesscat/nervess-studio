import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfo, ParamInfo } from "../api/types";
import { DeviceViewStrip, viewFor } from "./index";

const p = (id: string, name: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group: "", min: 0, max: 1, default: 0.5, unit: "normal", choices: [], ...extra,
});
const fx = (kind: string, params: ParamInfo[]): DeviceInfo => ({ kind, name: kind, role: "effect", category: "", description: "", params });
const DIVS = ["1/1", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16"];

const DELAY = fx("fx.delay", [
  p("mode", "Mode", { unit: "choice", choices: ["Stereo", "Ping-Pong", "Mono"], default: 1 }),
  p("sync", "Sync", { unit: "toggle", default: 1 }),
  p("division", "Division", { unit: "choice", choices: DIVS, default: 8 }),
  p("time", "Time", { min: 1, max: 4000, default: 375, unit: "ms" }),
  p("offset", "R Offset", { min: -0.5, max: 0.5, default: 0 }),
  p("feedback", "Feedback", { default: 0.5 }),
  p("mix", "Mix", { default: 0.3 }),
]);
const HALL = fx("fx.hall", [
  p("predelay", "Predelay", { min: 0, max: 500, default: 20, unit: "ms" }),
  p("decay", "Decay", { min: 0.3, max: 20, default: 2.5, unit: "seconds" }),
  p("size", "Size", { default: 0.7 }),
  p("early", "Early", { default: 0.3 }),
  p("mix", "Mix", { default: 0.3 }),
]);
const SPRING = fx("fx.spring", [p("decay", "Decay", { min: 0.5, max: 8, default: 2.5, unit: "seconds" }), p("mix", "Mix")]);

const render = (info: DeviceInfo) =>
  renderToStaticMarkup(<DeviceViewStrip device={{ id: 1, kind: info.kind, name: info.name, params: {}, bypass: false } as never} info={info} value={(q) => q.default} setMany={() => {}} />);

describe("delay and reverb views", () => {
  it("picks them by their params, effects only", () => {
    expect(viewFor(DELAY)?.name).toBe("delay");
    expect(viewFor(HALL)?.name).toBe("reverb");
    expect(viewFor(SPRING)?.name).toBe("reverb");
    expect(viewFor({ ...HALL, role: "instrument" })).toBeNull();
  });

  it("delay: synced to the division at the tempo, ping-pong taps on both sides", () => {
    const html = render(DELAY);
    expect(html).toContain("dv-delay");
    // 1/8. at the default 120 BPM.
    expect(html).toContain("1/8. (375 ms)");
    expect(html).toContain('class="dv-tap is-l"');
    expect(html).toContain('class="dv-tap is-r"');
    expect(html.match(/class="dv-handle/g)).toHaveLength(1);
  });

  it("reverb: predelay and decay handles, early ticks only with an early param", () => {
    const hall = render(HALL);
    expect(hall.match(/class="dv-handle/g)).toHaveLength(2);
    expect(hall).toContain("is-early");
    expect(hall).toContain("Decay 2.50 s</text>");
    const spring = render(SPRING);
    expect(spring.match(/class="dv-handle/g)).toHaveLength(1);
    expect(spring).not.toContain("is-early");
  });
});
