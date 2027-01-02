import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { arpCycle, arpeggiateChords } from "./arpeggio";

const n = (id: number, pitch: number, start = 0, length = 1, velocity = 0.8): Note => ({ id, pitch, start, length, velocity });
const cMajor = [n(3, 67), n(1, 60), n(2, 64)];
const pitches = (cycle: number[][]) => cycle.map((c) => c.join("+")).join(" ");

describe("arpeggiator", () => {
  it("builds each pattern's cycle across octaves", () => {
    expect(pitches(arpCycle(cMajor, "Up", 1))).toBe("60 64 67");
    expect(pitches(arpCycle(cMajor, "Down", 1))).toBe("67 64 60");
    expect(pitches(arpCycle(cMajor, "Up-down", 2))).toBe("60 64 67 72 76 79 76 72 67 64");
    expect(pitches(arpCycle(cMajor, "Down-up", 1))).toBe("67 64 60 64");
    // As played: in the order the notes were made (their ids).
    expect(pitches(arpCycle(cMajor, "As played", 1))).toBe("60 64 67");
    expect(pitches(arpCycle(cMajor, "Chord", 1))).toBe("60+64+67");
  });

  it("fills each chord's length at the rate and gate, replacing the chord", () => {
    const edit = arpeggiateChords([...cMajor, n(9, 72, 2, 1)], { pattern: "Up", rate: 0.25, gate: 0.5, octaves: 1 });
    expect(edit.remove.sort()).toEqual([1, 2, 3]);
    expect(edit.add.map((x) => x.pitch)).toEqual([60, 64, 67, 60]);
    expect(edit.add.map((x) => x.start)).toEqual([0, 0.25, 0.5, 0.75]);
    expect(edit.add.every((x) => x.length === 0.125)).toBe(true);
  });

  it("takes notes played almost together for the chord they are, and runs on the grid", () => {
    const played = [n(1, 60, 1.998, 0.5), n(2, 64, 2.021, 0.5), n(3, 67, 2.004, 0.5), n(4, 72, 2.25, 0.25)];
    const edit = arpeggiateChords(played, { pattern: "Up", rate: 0.25, gate: 1, octaves: 1 });
    expect(edit.remove.sort()).toEqual([1, 2, 3]);
    expect(edit.add.map((x) => [x.pitch, x.start])).toEqual([[60, 2], [64, 2.25]]);
    // A run of 64ths is a run, not a chord.
    expect(arpeggiateChords([0, 1, 2].map((i) => n(i, 60 + i, i / 16, 0.05)), { pattern: "Up", rate: 0.25, gate: 1, octaves: 1 }).remove).toEqual([]);
  });

  it("accents the beat and is repeatable when random", () => {
    const a = arpeggiateChords(cMajor.map((x) => ({ ...x, length: 2 })), { pattern: "Random", rate: 0.5, gate: 1, octaves: 2, seed: 7, accent: 0.25 });
    const b = arpeggiateChords(cMajor.map((x) => ({ ...x, length: 2 })), { pattern: "Random", rate: 0.5, gate: 1, octaves: 2, seed: 7, accent: 0.25 });
    expect(a).toEqual(b);
    expect(a.add[0].velocity).toBe(0.8);
    expect(a.add[1].velocity).toBe(0.6);
  });
});
