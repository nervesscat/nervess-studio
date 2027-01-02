import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { detectKey } from "./keyDetect";

let id = 0;
const line = (pitches: number[], length = 1): Note[] => pitches.map((pitch, i) => ({ id: ++id, pitch, start: i * length, length, velocity: 0.8 }));

describe("key detection", () => {
  it("finds major and minor keys", () => {
    // C major scale, tonic weighted.
    expect(detectKey(line([60, 62, 64, 65, 67, 69, 71, 72, 67, 64, 60, 60]))).toMatchObject({ root: 0, scale: "Major" });
    // A natural minor with the tonic leaned on.
    expect(detectKey(line([57, 59, 60, 62, 64, 65, 67, 69, 64, 60, 57, 57, 45], 1))).toMatchObject({ root: 9, scale: "Minor" });
    // G major (F#).
    expect(detectKey(line([55, 59, 62, 66, 67, 64, 60, 62, 55, 43]))).toMatchObject({ root: 7, scale: "Major" });
  });

  it("names a pentatonic riff as the pentatonic", () => {
    const riff = line([45, 57, 60, 62, 64, 67, 64, 62, 60, 57, 45]);
    expect(detectKey(riff)).toMatchObject({ root: 9, scale: "Minor pentatonic" });
  });

  it("tells a minor key from its relative major by the chord the notes open on", () => {
    const chords = (...of: number[][]): Note[] => of.flatMap((ch, i) => ch.map((pitch) => ({ id: ++id, pitch, start: i * 4, length: 4, velocity: 0.8 })));
    const [Am, F, C, G] = [[60, 69, 76], [60, 69, 77], [60, 67, 76], [59, 67, 74]]; // A minor with C at the bottom
    expect(detectKey(chords(Am, F, C, G))).toMatchObject({ root: 9, scale: "Minor" });
    expect(detectKey(chords(C, G, Am, F))).toMatchObject({ root: 0, scale: "Major" });
  });

  it("needs three pitch classes", () => {
    expect(detectKey(line([60, 64, 60]))).toBeNull();
  });
});
