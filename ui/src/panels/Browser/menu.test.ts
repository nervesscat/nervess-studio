import { describe, expect, it, vi } from "vitest";
import { isItem, type MenuItem } from "../../overlays/ContextMenu/menu";
import type { DeviceInfoWithPresets } from "../../api/types";
import { browserRowMenu } from "./menu";
import type { Row } from "./tree";

const poly = { kind: "synth.poly", name: "Poly", role: "instrument", presets: [{ name: "Warm Pad", params: {} }] } as unknown as DeviceInfoWithPresets;
const delay = { kind: "fx.delay", name: "Delay", role: "effect", presets: [] } as unknown as DeviceInfoWithPresets;
const row = (info: DeviceInfoWithPresets, preset?: string): Row => ({
  key: "k",
  type: preset ? "preset" : "device",
  depth: 1,
  label: preset ?? info.name,
  role: info.role,
  info,
  preset,
});
const labels = (m: ReturnType<typeof browserRowMenu>) => m.filter(isItem).map((i) => i.label);
const act = () => ({ add: vi.fn(), applyPreset: vi.fn(), toggle: vi.fn() });

describe("browser row menu", () => {
  it("puts an instrument on a new track or the selected one", () => {
    const a = act();
    const m = browserRowMenu(row(poly), { track: { id: 3, name: "Lead", kind: "instrument", hasInstrument: true }, device: null }, a);
    expect(labels(m)).toEqual(["Add Poly on a new track", "Replace the instrument of Lead", "Show 1 preset"]);
    (m.filter(isItem)[1] as MenuItem).run!();
    expect(a.add).toHaveBeenCalledWith({ track: 3 });
  });

  it("offers no track an instrument cannot go on", () => {
    const m = browserRowMenu(row(poly), { track: { id: 3, name: "Vox", kind: "audio", hasInstrument: false }, device: null }, act());
    expect(labels(m)).toEqual(["Add Poly on a new track", "Show 1 preset"]);
  });

  it("applies a preset to the selected device of its kind first", () => {
    const a = act();
    const m = browserRowMenu(row(poly, "Warm Pad"), { track: null, device: { id: 9, kind: "synth.poly", name: "Poly 1" } }, a);
    expect(labels(m)[0]).toBe("Apply to Poly 1");
    (m.filter(isItem)[0] as MenuItem).run!();
    expect(a.applyPreset).toHaveBeenCalled();
  });

  it("adds an effect to the selected track or the master", () => {
    const a = act();
    const m = browserRowMenu(row(delay), { track: { id: 2, name: "Bass", kind: "instrument", hasInstrument: true }, device: null }, a);
    expect(labels(m)).toEqual(["Add Delay to Bass", "Add Delay to Master"]);
    (m.filter(isItem)[1] as MenuItem).run!();
    expect(a.add).toHaveBeenCalledWith({ master: true });
  });
});
