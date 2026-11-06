import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { arpeggiate, chordName, describeChords, invert, scaleChord, scaleStep, snapToScale, strum, transposeInScale } from "./harmony";
import { applyFunction, chordPitches } from "./tools";

const n = (id: number, pitch: number, start = 0, length = 1): Note => ({ id, pitch, start, length, velocity: 0.8 });

describe("scale tools", () => {
  it("snaps to the nearest scale note and steps by degrees", () => {
    expect(snapToScale(61, 0, "Major")).toBe(60);
    expect(snapToScale(63, 9, "Minor")).toBe(62); // A minor: D# → D
    expect(scaleStep(60, 1, 0, "Major")).toBe(62);
    expect(scaleStep(64, 1, 0, "Major")).toBe(65);
    expect(scaleStep(71, 1, 0, "Major")).toBe(72);
    expect(scaleStep(60, -1, 0, "Major")).toBe(59);
    expect(scaleStep(60, 7, 0, "Major")).toBe(72);
    expect(scaleStep(62, 1, 0, "Chromatic")).toBe(63);
    expect(transposeInScale([n(1, 127)], 1, 0, "Major")).toBeNull();
  });

  it("builds chords from the scale", () => {
    expect(scaleChord(62, 3, 0, "Major")).toEqual([62, 65, 69]); // Dm
    expect(scaleChord(67, 4, 0, "Major")).toEqual([67, 71, 74, 77]); // G7
    expect(chordPitches(69, "Scale triad", { root: 9, scale: "Minor" })).toEqual([69, 72, 76]); // Am
    expect(chordPitches(60, "Major")).toEqual([60, 64, 67]);
  });

  it("names chords, inversions and progressions", () => {
    expect(chordName([60, 64, 67])).toBe("C");
    expect(chordName([57, 60, 64])).toBe("Am");
    expect(chordName([60, 64, 69])).toBe("Am/C");
    expect(chordName([62, 65, 69, 72])).toBe("Dm7");
    expect(chordName([67, 71, 74, 77])).toBe("G7");
    expect(chordName([60, 64, 67, 71])).toBe("Cmaj7");
    expect(chordName([60, 61, 62])).toBeNull();
    expect(chordName([60, 72])).toBeNull();
    const prog = [60, 64, 67].map((p, i) => n(i, p, 0)).concat([57, 60, 64].map((p, i) => n(10 + i, p, 4)));
    expect(describeChords(prog)).toBe("C – Am");
  });

  it("arpeggiates, strums and inverts chords", () => {
    const c = [n(1, 64), n(2, 60), n(3, 67)];
    expect(arpeggiate(c, 0.25).map((x) => [x.pitch, x.start, x.length])).toEqual([[60, 0, 0.25], [64, 0.25, 0.25], [67, 0.5, 0.25]]);
    expect(arpeggiate(c, 0.25, true).map((x) => x.pitch)).toEqual([67, 64, 60]);
    const s = strum(c, 0.05);
    expect(s.map((x) => x.start)).toEqual([0, 0.05, 0.1]);
    expect(s.every((x) => Math.abs(x.start + x.length - 1) < 1e-9)).toBe(true);
    expect(invert(c, true).map((x) => x.pitch).sort()).toEqual([64, 67, 72]);
    expect(invert(c, false).map((x) => x.pitch).sort()).toEqual([55, 60, 64]);
    expect(invert([n(1, 60)], true)[0].pitch).toBe(60);
    expect(applyFunction("Invert up", c, { root: 0, scale: "Major", grid: 0.25 }).length).toBe(3);
  });
});
