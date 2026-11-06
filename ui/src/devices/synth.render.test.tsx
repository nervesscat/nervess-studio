import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfo, ParamInfo } from "../api/types";
import { DeviceViewStrip, viewFor } from "./index";

const p = (id: string, name: string, group: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group, min: 0, max: 1, default: 0.5, unit: "normal", choices: [], ...extra,
});
const synth = (kind: string, params: ParamInfo[]): DeviceInfo => ({ kind, name: kind, role: "instrument", category: "", description: "", params });

const CHORDS = ["Off", "Major", "Minor", "Octave", "Power", "Maj7", "Min7", "Sus4", "Dim"];
const CHIP = synth("synth.chip", [
  p("arp", "Arpeggio", "Arp", { unit: "choice", choices: CHORDS, default: 0, max: 8 }),
  p("arp_rate", "Arp Rate", "Arp", { min: 1, max: 60, default: 20, unit: "hz" }),
]);
const TABLES = ["Upper Waves", "PWM", "Vocal", "Sync Sweep", "Organ", "FM Digital", "Metallic", "Resonant"];
const WAVE = synth("synth.wave", [
  p("table", "Table", "Wave", { unit: "choice", choices: TABLES, default: 0, max: 7 }),
  p("position", "Position", "Wave", { default: 0.2 }),
  p("interpolate", "Interpolate", "Wave", { unit: "toggle", default: 0 }),
  p("cutoff", "Cutoff", "Filter", { min: 20, max: 20_000, default: 8000, unit: "hz" }),
]);

const render = (info: DeviceInfo, vals: Record<string, number> = {}) =>
  renderToStaticMarkup(
    <DeviceViewStrip device={{ id: 1, kind: info.kind, name: info.name, params: {}, bypass: false } as never} info={info} value={(q) => vals[q.id] ?? q.default} setMany={() => {}} />,
  );

describe("instrument views", () => {
  it("picks the arp and wavetable views for instruments only", () => {
    expect(viewFor(CHIP)?.name).toBe("arp");
    expect(viewFor(WAVE)?.name).toBe("wavetable");
    expect(viewFor({ ...CHIP, role: "effect" })).toBeNull();
    expect(viewFor(synth("synth.x", [p("arp", "Arpeggio", "", { unit: "choice", choices: ["Off", "Weird"] })]))).toBeNull();
    expect(viewFor(synth("synth.x", [p("table", "Table", "", { unit: "choice", choices: ["Custom"] }), p("position", "Position", "")]))).toBeNull();
  });

  it("arp: a chip per chord, a lit cell per step, the step time from the rate", () => {
    const off = render(CHIP);
    expect(off.match(/class="dv-chip/g)).toHaveLength(CHORDS.length);
    expect(off.match(/class="dv-arp-cell is-off/g)).toHaveLength(16);
    const maj = render(CHIP, { arp: 5, arp_rate: 20 });
    expect(maj.match(/class="dv-arp-cell/g)).toHaveLength(16);
    expect(maj.match(/dv-arp-cell is-start/g)).toHaveLength(4);
    expect(maj).toContain("Maj7 (0 4 7 11)");
    expect(maj).toContain("50 ms/step");
    expect(maj).toMatch(/aria-checked="true"[^>]*>Maj7</);
  });

  it("wavetable: a stack of waves with the current one lit and drawn large", () => {
    const html = render(WAVE, { table: 1, position: 0.5 });
    expect(html.match(/class="dv-wave-frame"/g)).toHaveLength(12);
    expect(html).toContain("dv-wave-now");
    expect(html).toContain("PWM, position 0.50 (wave 33 of 64)");
    expect(render(WAVE, { position: 0.9 })).not.toBe(render(WAVE, { position: 0.1 }));
  });
});
