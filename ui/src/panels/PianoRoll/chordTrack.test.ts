import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { chordTrack, chordTrackText } from "./chordTrack";

let id = 0;
const n = (pitch: number, start: number, length: number): Note => ({ id: ++id, pitch, start, length, velocity: 0.8 });
const triad = (root: number, minor: boolean, start: number, length = 1) => [n(root, start, length), n(root + (minor ? 3 : 4), start, length), n(root + 7, start, length)];

describe("chord track", () => {
  it("names each chord where the sounding notes change", () => {
    const notes = [...triad(60, false, 0), ...triad(57, true, 1), ...triad(65, false, 2), ...triad(67, false, 3)];
    const spans = chordTrack(notes, 4);
    expect(chordTrackText(spans)).toBe("C | Am | F | G");
    expect(spans.map((s) => [s.start, s.end])).toEqual([
      [0, 1],
      [1, 2],
      [2, 3],
      [3, 4],
    ]);
  });

  it("a held chord under a moving melody keeps its name; passing tones do not split it", () => {
    // C major held for 2 beats; a melody E, F (passing, short), G over it.
    const notes = [...triad(48, false, 0, 2), n(76, 0, 0.9), n(77, 0.9, 0.1), n(79, 1, 1)];
    const spans = chordTrack(notes, 4);
    expect(chordTrackText(spans)).toBe("C");
    expect(spans[0]).toMatchObject({ start: 0, end: 2 });
  });

  it("leaves silence and notes past the clip out", () => {
    const notes = [...triad(60, false, 0), ...triad(62, true, 2), ...triad(64, true, 8)];
    const spans = chordTrack(notes, 4);
    expect(chordTrackText(spans)).toBe("C | Dm");
    expect(spans[1].start).toBe(2);
  });
});
