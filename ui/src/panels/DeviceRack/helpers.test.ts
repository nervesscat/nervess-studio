import { describe, expect, it } from "vitest";
import type { Device, DeviceInfo, ParamInfo, Project } from "../../api/types";
import { editorTrouble, abCopyAToB, abHeard, abSwitch, byCategory, defaultsOf, emptyAb, filterGroups, groupParams, isHostedKind, isChanged, matchingPreset, ownerOf, presetCommands, presetsOf, presetValues, randomValues, setParamsCommand, stepPreset } from "./helpers";
import { useUserPresets } from "../../lib/userPresets";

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

describe("A/B compare", () => {
  it("switching stores the live params and applies the other slot in one SetParams", () => {
    const first = abSwitch(emptyAb(), device({ a: 0.2 }), info);
    expect(first.command).toBeNull();
    expect(first.ab.active).toBe("b");
    // edit on B, then go back to A: only the changed params move
    const back = abSwitch(first.ab, device({ a: 0.9, b: 0.1 }), info);
    expect(back.ab.active).toBe("a");
    expect(back.ab.b).toEqual({ a: 0.9, b: 0.1, c: 0 });
    expect(back.command).toEqual({ type: "set_params", device: 9, params: { a: 0.2, b: 0.5 } });
  });

  it("shows the slot that is heard after the switch was undone, and keeps both", () => {
    const onB = abSwitch(emptyAb(), device({ a: 0.2 }), info).ab;
    const back = abSwitch(onB, device({ a: 0.9 }), info).ab;
    expect(abHeard(back, device({ a: 0.2 }), info).active).toBe("a");
    const undone = abHeard(back, device({ a: 0.9 }), info);
    expect(undone.active).toBe("b");
    const again = abSwitch(undone, device({ a: 0.9 }), info);
    expect(again.command).toEqual({ type: "set_params", device: 9, params: { a: 0.2 } });
    // Turned by hand on A: still A.
    expect(abHeard(back, device({ a: 0.4 }), info).active).toBe("a");
  });

  it("copies A to B, applying it when B is live", () => {
    const onA = abCopyAToB(emptyAb(), device({ a: 0.3 }), info);
    expect(onA.command).toBeNull();
    expect(onA.ab.b).toEqual({ a: 0.3, b: 0.5, c: 0 });
    const onB = abCopyAToB({ active: "b", a: { a: 0.3, b: 0.5, c: 0 }, b: null }, device({ a: 0.7 }), info);
    expect(onB.command).toEqual({ type: "set_params", device: 9, params: { a: 0.3 } });
    expect(onB.ab.b).toEqual(onB.ab.a);
  });
});

describe("param ergonomics", () => {
  const groups = groupParams([
    { ...param("cutoff", "Filter"), name: "Cutoff" },
    { ...param("res", "Filter"), name: "Resonance" },
    { ...param("attack", "Amp Env"), name: "Attack" },
  ]);

  it("filters by name, id or group, all terms must match", () => {
    expect(filterGroups(groups, "").map((g) => g.params.length)).toEqual([2, 1]);
    expect(filterGroups(groups, "CUT").flatMap((g) => g.params.map((p) => p.id))).toEqual(["cutoff"]);
    expect(filterGroups(groups, "env").flatMap((g) => g.params.map((p) => p.id))).toEqual(["attack"]);
    expect(filterGroups(groups, "filter res").flatMap((g) => g.params.map((p) => p.id))).toEqual(["res"]);
    expect(filterGroups(groups, "nothing")).toEqual([]);
  });

  it("marks params changed from their default", () => {
    const d = device({ a: 0.5, b: 0.9 });
    expect(info.params.map((p) => isChanged(d, p))).toEqual([false, true, false]);
  });

  it("resets a set of params with one set_params listing only changed ones", () => {
    const d = device({ a: 1, b: 0.5, c: 0.3 });
    const osc = groupParams(info.params)[0].params;
    expect(setParamsCommand(d, info, defaultsOf(osc))).toEqual({ type: "set_params", device: 9, params: { a: 0.5, c: 0 } });
    expect(setParamsCommand(device({}), info, defaultsOf(info.params))).toBeNull();
  });
});

describe("isHostedKind", () => {
  it("tells plugin devices from built-in ones", () => {
    expect(isHostedKind("clap:org.surge-synth-team.surge-xt")).toBe(true);
    expect(isHostedKind("vst3:0123456789ABCDEF0123456789ABCDEF")).toBe(true);
    expect(isHostedKind("synth.basic")).toBe(false);
    expect(isHostedKind("clap:")).toBe(false);
  });
});

describe("saved presets in a device's own list", () => {
  const info = { kind: "fx.x", name: "X", params: [{ id: "mix", name: "Mix", group: "", min: 0, max: 1, default: 0.5, unit: "normal", choices: [] }], presets: [{ name: "Dry", tags: [], params: { mix: 0 } }, { name: "Wet", tags: [], params: { mix: 1 } }] } as unknown as DeviceInfo;
  const dev = (params: Record<string, number>, data: Record<string, string> = {}) => ({ id: 4, kind: "fx.x", name: "X", params, data, bypass: false });
  const saved = (name: string, mix: number, data: Record<string, string> = {}) => ({ name, kind: "fx.x", tags: [], category: "", params: { mix }, data, created: 0, modified: 0, favourite: false });

  it("come first, take the place of a factory one with their name, and load with their samples", () => {
    useUserPresets.setState({ list: [saved("Mine", 0.3, { kit: "/a" }), saved("Wet", 0.9), { ...saved("Other", 0), kind: "fx.y" }] });
    try {
      const all = presetsOf(info);
      expect(all.map((p) => p.name)).toEqual(["Mine", "Wet", "Dry"]);
      expect(presetCommands(dev({ mix: 0.3 }, { old: "/b" }), info, all[0])).toEqual([
        { type: "set_device_data", device: 4, key: "kit", value: "/a" },
        { type: "set_device_data", device: 4, key: "old", value: "" },
      ]);
      expect(matchingPreset(dev({ mix: 0.3 }), info)).toBe("");
      expect(matchingPreset(dev({ mix: 0.3 }, { kit: "/a" }), info)).toBe("Mine");
      expect(matchingPreset(dev({ mix: 0.9 }), info)).toBe("Wet");
    } finally {
      useUserPresets.setState({ list: [] });
    }
  });
});

describe("a plugin's own window", () => {
  it("says why it did not open, and where the controls are when it has none", () => {
    expect(editorTrouble("Vital", "the plugin has no editor")).toBe("Vital has no window of its own. Its controls are on its card here.");
    expect(editorTrouble("Vital", "No display")).toBe("Vital's window did not open: No display");
  });
});
