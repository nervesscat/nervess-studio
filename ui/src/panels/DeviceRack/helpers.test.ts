import { describe, expect, it } from "vitest";
import type { Device, DeviceInfo, ParamInfo, Project } from "../../api/types";
import { byCategory, groupParams, matchingPreset, ownerOf, presetValues, randomValues, setParamsCommand, stepPreset } from "./helpers";

const param = (id: string, group: string, def = 0.5): ParamInfo => ({ id, name: id, min: 0, max: 1, default: def, unit: "normal", choices: [], group });

const info = {
  kind: "fx.test",
  name: "Test",
  role: "effect",
  category: "Dynamics",
  description: "",
  params: [param("a", "Osc"), param("b", "Filter"), param("c", "Osc", 0)],
  presets: [{ name: "Wide", tags: [], params: [["a", 1]] }],
} as DeviceInfo;

const device = (params: Record<string, number>): Device => ({ id: 9, kind: "fx.test", name: "Test", params, data: {}, bypass: false });

describe("device rack helpers", () => {
  it("groups params in first-seen order", () => {
    const g = groupParams(info.params);
    expect(g.map((x) => x.name)).toEqual(["Osc", "Filter"]);
    expect(g[0].params.map((p) => p.id)).toEqual(["a", "c"]);
  });

  it("applies a preset as one SetParams listing only what changes", () => {
    const d = device({ a: 0.5, b: 0.9, c: 0 });
    const target = presetValues(info, { name: "Wide", tags: [], params: { a: 1 } });
    expect(setParamsCommand(d, info, target)).toEqual({ type: "set_params", device: 9, params: { a: 1, b: 0.5 } });
    expect(setParamsCommand(device({}), info, presetValues(info, null))).toBeNull();
  });

  it("recognises the preset the params match", () => {
    expect(matchingPreset(device({ a: 1 }), info)).toBe("Wide");
    expect(matchingPreset(device({ a: 1, b: 0.2 }), info)).toBe("");
  });

  it("finds a device's owner and sorts devices by category", () => {
    const project = {
      tracks: [{ id: 1, instrument: device({}), bus: { effects: [] } }],
      master: { effects: [{ ...device({}), id: 4 }] },
    } as unknown as Project;
    expect(ownerOf(project, 9)).toBe(1);
    expect(ownerOf(project, 4)).toBeNull();
    expect(ownerOf(project, 5)).toBeUndefined();
    const cats = byCategory([info, { ...info, kind: "fx.a", name: "Alpha", category: "Delay" }], "effect");
    expect(cats.map(([c]) => c)).toEqual(["Delay", "Dynamics"]);
  });
});

describe("rack tools", () => {
  it("randomises within range and keeps output levels", () => {
    const withLevel = { ...info, params: [...info.params, { ...param("level", "Out", 0.8), name: "Level" }] } as DeviceInfo;
    const v = randomValues(withLevel, device({ level: 0.3 }), () => 0.999);
    expect(v.a).toBeCloseTo(0.999);
    expect(v.level).toBe(0.3);
  });

  it("steps through presets, wrapping", () => {
    const ps = [{ name: "A", tags: [], params: {} }, { name: "B", tags: [], params: {} }];
    expect(stepPreset(ps, "A", 1)?.name).toBe("B");
    expect(stepPreset(ps, "B", 1)?.name).toBe("A");
    expect(stepPreset(ps, "", -1)?.name).toBe("B");
    expect(stepPreset([], "", 1)).toBeNull();
  });
});
