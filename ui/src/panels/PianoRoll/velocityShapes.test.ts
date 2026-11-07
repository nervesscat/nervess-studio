import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { shapeVelocity } from "./velocityShapes";

const n = (id: number, start: number, velocity: number): Note => ({ id, pitch: 60, start, length: 0.25, velocity });
const vels = (ns: Note[]) => ns.map((x) => x.velocity);

describe("velocity shapes", () => {
  it("ramps across the notes' span", () => {
    expect(vels(shapeVelocity([n(1, 0, 0.5), n(2, 1, 0.5), n(3, 2, 0.5)], { kind: "ramp", from: 0.4, to: 1 }))).toEqual([0.4, 0.7, 1]);
  });

  it("compresses and expands around the mean, inside 1..100 %", () => {
    const notes = [n(1, 0, 0.2), n(2, 1, 0.6)];
    expect(vels(shapeVelocity(notes, { kind: "compress", amount: 0.5 }))).toEqual([0.3, 0.5]);
    expect(vels(shapeVelocity(notes, { kind: "expand", amount: 0.5 }))).toEqual([0.1, 0.7]);
    expect(vels(shapeVelocity([n(1, 0, 0.05), n(2, 1, 0.95)], { kind: "expand", amount: 1 }))).toEqual([0.01, 1]);
  });

  it("accents notes on the beat", () => {
    expect(vels(shapeVelocity([n(1, 0, 0.5), n(2, 0.5, 0.5)], { kind: "accent", every: 1, amount: 0.2 }))).toEqual([0.6, 0.45]);
  });
});
