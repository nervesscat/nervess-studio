import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { strumChords } from "./strum";

const n = (id: number, pitch: number, start: number, length = 1, velocity = 1): Note => ({ id, pitch, start, length, velocity });
const chord = (start: number, base: number) => [n(base, 60, start), n(base + 1, 64, start), n(base + 2, 67, start)];

describe("strum", () => {
  it("down strums low to high, keeping the ends, with a velocity taper", () => {
    const out = strumChords(chord(0, 1), { spread: 0.1, direction: "Down", taper: 0.2 });
    const by = new Map(out.map((x) => [x.pitch, x]));
    expect([60, 64, 67].map((p) => by.get(p)!.start)).toEqual([0, 0.1, 0.2]);
    expect([60, 64, 67].map((p) => by.get(p)!.start + by.get(p)!.length)).toEqual([1, 1, 1]);
    expect([60, 64, 67].map((p) => by.get(p)!.velocity)).toEqual([1, 0.9, 0.8]);
  });

  it("up and alternate reverse the order; single notes stay", () => {
    const up = strumChords(chord(0, 1), { spread: 0.1, direction: "Up", taper: 0 });
    expect(up.find((x) => x.pitch === 67)!.start).toBe(0);
    const alt = strumChords([...chord(0, 1), ...chord(1, 4), n(9, 72, 3)], { spread: 0.1, direction: "Alternate", taper: 0 });
    expect(alt.find((x) => x.id === 1)!.start).toBe(0);
    expect(alt.find((x) => x.id === 6)!.start).toBe(1);
    expect(alt.find((x) => x.id === 9)!.start).toBe(3);
  });
});
