import { describe, expect, it } from "vitest";
import type { DeviceInfo } from "../../api/types";
import { factText, genres, grouped, keyLabel, parsePinValue, pinFor, pinnable, scopeQuery, withNames, type Fact } from "./model";

const fact = (key: string): Fact => ({ key, value: 1, text: "", evidence: 1, confidence: "low" });

describe("taste panel model", () => {
  it("groups facts by area in a fixed order, unknown keys last", () => {
    const g = grouped(["agent:claude", "tempo", "param:fx.delay/mix", "mix:level", "device:fx.delay", "weird"].map(fact));
    expect(g.map((x) => x.id)).toEqual(["project", "mix", "sounds", "agents", "other"]);
    expect(g[2].facts.map((f) => f.key)).toEqual(["param:fx.delay/mix", "device:fx.delay"]);
    expect(grouped([])).toEqual([]);
  });

  it("names the devices in a fact's words", () => {
    const names = new Map([["fx.eq", "Parametric EQ"], ["synth.poly", "Poly"]]);
    expect(withNames("synth.poly > fx.eq, -3 dB, F4–F6", names)).toBe("Poly → Parametric EQ, -3 dB, F4–F6");
    expect(withNames("fx.gone on 2 tracks", names)).toBe("fx.gone on 2 tracks");
  });

  it("labels keys with device names", () => {
    const names = new Map([["synth.mono", "Mono"]]);
    expect(keyLabel("param:synth.mono/cutoff", names)).toBe("Mono › cutoff");
    expect(keyLabel("device:synth.mono", names)).toBe("Mono");
    expect(keyLabel("device:fx.eq")).toBe("fx.eq");
    expect(keyLabel("mix:reverb")).toBe("Reverb amount");
    expect(keyLabel("role:bass")).toBe("Bass");
    expect(keyLabel("tempo")).toBe("Tempo");
    expect(keyLabel("said:12")).toBe("#12");
    expect(keyLabel("adjust:param:synth.mono/cutoff", names)).toBe("Agents' Mono › cutoff");
    expect(keyLabel("adjust:mix:level")).toBe("Agents' levels");
    expect(grouped([fact("adjust:tempo")])[0].id).toBe("agents");
  });

  it("pins numbers as numbers and words as words", () => {
    expect(parsePinValue(" 124 ")).toBe(124);
    expect(parsePinValue("-8.5")).toBe(-8.5);
    expect(parsePinValue("A minor")).toBe("A minor");
    expect(parsePinValue("1e3")).toBe("1e3");
    expect(parsePinValue("  ")).toBeNull();
    expect(pinnable("tempo") && !pinnable("said:3") && !pinnable("agent:claude")).toBe(true);
  });

  it("takes a number where a number was learnt, with its unit, and refuses a word", () => {
    expect(["124", "120 bpm", "120,5", "-6 dB"].map((t) => pinFor(115, t))).toEqual([{ value: 124 }, { value: 120 }, { value: 120.5 }, { value: -6 }]);
    expect(pinFor(115, "115fast")).toEqual({ error: "Type a number, such as 115" });
    expect(pinFor("A minor", "D dorian")).toEqual({ value: "D dorian" });
    expect(pinFor(115, " ")).toBeNull();
  });

  it("names a parameter and writes its values as its knob does", () => {
    const params = [{ id: "cutoff", name: "Cutoff", min: 20, max: 20000, default: 1000, unit: "hz", choices: [], group: "VCF" }];
    const devices = [{ kind: "synth.basic", name: "Basic", params }] as unknown as DeviceInfo[];
    const names = new Map([["synth.basic", "Basic"]]);
    const key = "param:synth.basic/cutoff";
    expect(keyLabel(key, names, devices)).toBe("Basic › Cutoff");
    expect(factText({ key, text: "1200 (800–2000), turned 3×" }, names, devices)).toBe("1.2 kHz (800 Hz–2.0 kHz), turned 3×");
    expect(keyLabel(`adjust:${key}`, names, devices)).toBe("Agents' Basic › Cutoff");
    expect(factText({ key: `adjust:${key}`, text: "you turn agents' values down: 2000 → 800 (4×)" }, names, devices)).toBe("you turn agents' values down: 2.0 kHz → 800 Hz (4×)");
    expect(pinFor(1200, "1.5k", devices[0].params[0])).toEqual({ value: 1500 });
    expect(factText({ key: "tempo", text: "115 bpm (115–120)" }, names, devices)).toBe("115 bpm (115–120)");
  });

  it("scopes and genres", () => {
    expect(scopeQuery({ kind: "all" })).toBe("");
    expect(scopeQuery({ kind: "project", project: "Night & Day" })).toBe("project=Night%20%26%20Day");
    expect(scopeQuery({ kind: "genre", genre: "techno" })).toBe("genre=techno");
    expect(genres({ pins: [], forgotten: [], genres: { a: "techno", b: "ambient", c: "techno", d: "" } })).toEqual(["ambient", "techno"]);
    expect(genres(undefined)).toEqual([]);
    expect(genres({ pins: [], forgotten: [], genres: { a: "techno" } }, { a: "techno", b: "house" })).toEqual(["house", "techno"]);
  });
});
