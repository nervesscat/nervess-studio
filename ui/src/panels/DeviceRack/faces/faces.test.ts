import { describe, expect, it } from "vitest";
import type { DeviceInfo, ParamInfo } from "../../../api/types";
import { layoutAlgorithm, parseAlgorithm } from "./algorithm";
import { faceFor, fmLayout } from "./detect";
import { dragHandle, envelopePoints, findEnvelope } from "./envelope";

/** Modulator masks per operator and the carrier mask, as FM4 defines its algorithms. */
const masks = (label: string) => {
  const a = parseAlgorithm(label)!;
  const mods = [1, 2, 3, 4].map((op) => a.edges.filter(([, to]) => to === op).reduce((m, [from]) => m | (1 << (from - 1)), 0));
  return { mods, carriers: a.carriers.reduce((m, c) => m | (1 << (c - 1)), 0) };
};

const p = (id: string, name: string, group: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group, min: 0, max: 1, default: 0.5, unit: "normal", choices: [], ...extra,
});

describe("FM algorithm labels", () => {
  it("read the eight FM4 algorithms as the synth wires them", () => {
    expect(masks("1: 4>3>2>1")).toEqual({ mods: [0b0010, 0b0100, 0b1000, 0], carriers: 0b0001 });
    expect(masks("2: (4+3)>2>1")).toEqual({ mods: [0b0010, 0b1100, 0, 0], carriers: 0b0001 });
    expect(masks("3: (4 + 3>2)>1")).toEqual({ mods: [0b1010, 0b0100, 0, 0], carriers: 0b0001 });
    expect(masks("4: (4>3 + 2)>1")).toEqual({ mods: [0b0110, 0, 0b1000, 0], carriers: 0b0001 });
    expect(masks("5: 4>3 + 2>1")).toEqual({ mods: [0b0010, 0, 0b1000, 0], carriers: 0b0101 });
    expect(masks("6: 4>(3, 2, 1)")).toEqual({ mods: [0b1000, 0b1000, 0b1000, 0], carriers: 0b0111 });
    expect(masks("7: 4>3 + 2 + 1")).toEqual({ mods: [0, 0, 0b1000, 0], carriers: 0b0111 });
    expect(masks("8: 4 + 3 + 2 + 1")).toEqual({ mods: [0, 0, 0, 0], carriers: 0b1111 });
  });

  it("has no diagram for a bare number or a malformed label", () => {
    expect(parseAlgorithm("12")).toBeNull();
    expect(parseAlgorithm("1: 4>(3")).toBeNull();
    expect(parseAlgorithm("Stack")).toBeNull();
  });

  it("lays carriers on the bottom row and stacks modulators above", () => {
    const lay = layoutAlgorithm(parseAlgorithm("5: 4>3 + 2>1")!);
    const at = Object.fromEntries(lay.ops.map((o) => [o.op, [o.row, o.col]]));
    expect(lay.rows).toBe(2);
    expect(at[1]).toEqual([0, 0]);
    expect(at[3]).toEqual([0, 1]);
    expect(at[2]).toEqual([1, 0]);
    expect(at[4]).toEqual([1, 1]);
    const stack = layoutAlgorithm(parseAlgorithm("1: 4>3>2>1")!);
    expect(stack.rows).toBe(4);
    expect(stack.cols).toBe(1);
  });
});

describe("envelopes", () => {
  const adsr = [
    p("op1_attack", "Attack", "Op 1", { max: 10, unit: "seconds" }),
    p("op1_decay", "Decay", "Op 1", { max: 20, unit: "seconds" }),
    p("op1_sustain", "Sustain", "Op 1"),
    p("op1_release", "Release", "Op 1", { max: 20, unit: "seconds" }),
  ];
  const g = { seg: 30, hold: 20, height: 40 };

  it("finds ADSR by names and rate/level by R1..L4", () => {
    expect(findEnvelope(adsr)?.kind).toBe("adsr");
    const rl = [1, 2, 3, 4].flatMap((k) => [p(`op1_r${k}`, `R${k}`, "Op 1", { max: 99 }), p(`op1_l${k}`, `L${k}`, "Op 1", { max: 99 })]);
    expect(findEnvelope(rl)?.kind).toBe("rl");
    expect(findEnvelope(adsr.slice(0, 3))).toBeNull();
  });

  it("draws sustain at its level and drags the decay handle in both axes", () => {
    const env = findEnvelope(adsr)!;
    const vals: Record<string, number> = { op1_attack: 5, op1_decay: 10, op1_sustain: 0.25, op1_release: 0 };
    const pts = envelopePoints(env, (q) => vals[q.id], g);
    expect(pts[1]).toMatchObject({ x: 15, y: 0 });
    expect(pts[2].y).toBeCloseTo(30);
    const moved = dragHandle(pts[2], (q) => vals[q.id], 15, -10, g);
    expect(moved.op1_decay).toBeCloseTo(20);
    expect(moved.op1_sustain).toBeCloseTo(0.5);
    expect(Object.keys(moved).sort()).toEqual(["op1_decay", "op1_sustain"]);
  });

  it("rate handles move the other way: right is slower", () => {
    const rl = [1, 2, 3, 4].flatMap((k) => [p(`r${k}`, `R${k}`, "EG", { max: 99 }), p(`l${k}`, `L${k}`, "EG", { max: 99 })]);
    const env = findEnvelope(rl)!;
    const pts = envelopePoints(env, () => 50, g);
    const h = pts.find((pt) => pt.xParam?.id === "r1")!;
    expect(dragHandle(h, () => 50, 10, 0, g).r1).toBeLessThan(50);
  });
});

describe("face detection", () => {
  const fm: DeviceInfo = {
    kind: "synth.fm4", name: "FM4", role: "instrument", category: "FM", description: "",
    params: [
      p("op1_level", "Level", "Op 1"),
      p("op2_level", "Level", "Op 2"),
      p("algorithm", "Algorithm", "Global", { unit: "choice", choices: ["1: 2>1", "2: 2 + 1"], max: 1 }),
      p("feedback", "Feedback", "Global"),
      p("gain", "Gain", ""),
    ],
  };

  it("reads FM synths from operator groups and an algorithm choice", () => {
    const l = fmLayout(fm.params)!;
    expect(l.ops.map((o) => o.op)).toEqual([1, 2]);
    expect(l.ops[0].level?.id).toBe("op1_level");
    expect(l.algorithm?.id).toBe("algorithm");
    expect(l.feedback?.id).toBe("feedback");
    expect(l.globals.map((x) => x.id)).toEqual(["feedback", "gain"]);
    expect(faceFor(fm)).toEqual({ face: "fm" });
  });

  it("uses hints for panels and nothing for a plain device", () => {
    const plain: DeviceInfo = { ...fm, kind: "fx.delay", params: [p("time", "Time", "")] };
    expect(faceFor(plain)).toBeNull();
    expect(faceFor({ ...plain, kind: "synth.poly" })).toEqual({ face: "panel", theme: "juno" });
    expect(faceFor({ ...plain, kind: "synth.obx" })).toEqual({ face: "panel", theme: "oberheim" });
    expect(faceFor({ ...plain, kind: "synth.cs80" })).toEqual({ face: "panel", theme: "yamaha" });
    expect(faceFor({ ...plain, kind: "synth.jupiter" })).toEqual({ face: "panel", theme: "juno" });
    expect(faceFor({ ...plain, kind: "synth.ms20" })).toEqual({ face: "panel", theme: "korg" });
    expect(faceFor(fm, { "synth.fm4": { face: "none" } })).toBeNull();
  });
});
