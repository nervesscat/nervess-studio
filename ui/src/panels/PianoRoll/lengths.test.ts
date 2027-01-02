import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { applyLength, fixedLength, legatoWithGap, scaleLength } from "./lengths";

const n = (id: number, start: number, length: number): Note => ({ id, pitch: 60 + id, start, length, velocity: 0.8 });

describe("length tools", () => {
  it("sets, scales and keeps a minimum", () => {
    expect(fixedLength([n(1, 0, 3)], 0.25)[0].length).toBe(0.25);
    expect(scaleLength([n(1, 0, 1)], 2)[0].length).toBe(2);
    expect(scaleLength([n(1, 0, 1 / 64)], 0.5)[0].length).toBe(1 / 64);
  });

  it("makes notes legato with a gap or an overlap, chords sharing the next start", () => {
    const notes = [n(1, 0, 0.25), n(2, 0, 0.25), n(3, 1, 0.25), n(4, 2, 0.5)];
    expect(legatoWithGap(notes, notes, 0).map((x) => x.length)).toEqual([1, 1, 1, 0.5]);
    expect(legatoWithGap(notes, notes, 0.125).map((x) => x.length)).toEqual([0.875, 0.875, 0.875, 0.5]);
    expect(applyLength({ kind: "legato", gap: -0.0625 }, notes, notes, 4)[0].length).toBe(1.0625);
    // A bar is the clip's: three beats in 3/4.
    expect(applyLength({ kind: "bar" }, notes, notes, 3)[0].length).toBe(3);
    // Only the given notes change, but the next start comes from every note.
    expect(legatoWithGap([notes[0]], notes, 0)[0].length).toBe(1);
  });
});
