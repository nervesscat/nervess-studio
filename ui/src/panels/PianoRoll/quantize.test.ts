import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { MIN_LENGTH } from "./geometry";
import { humanizeNotes, seededRandom, TICKS_PER_BEAT } from "./humanize";
import { DEFAULT_QUANTIZE, quantizeNotes, type QuantizeSettings } from "./quantize";

const note = (id: number, start: number, length = 0.25, velocity = 0.8, pitch = 60): Note => ({ id, pitch, start, length, velocity });
const q = (o: Partial<QuantizeSettings> = {}): QuantizeSettings => ({ ...DEFAULT_QUANTIZE, grid: 0.25, ...o });
/** Applies the result over the input, as the studio would. */
const applied = (notes: Note[], s: QuantizeSettings) => {
  const out = new Map(quantizeNotes(notes, s).map((n) => [n.id, n]));
  return notes.map((n) => out.get(n.id) ?? n);
};

describe("quantizeNotes", () => {
  it("at 100 % puts starts on the grid and keeps lengths", () => {
    const [a] = quantizeNotes([note(1, 0.3, 0.4)], q());
    expect(a).toMatchObject({ start: 0.25, length: 0.4 });
    expect(quantizeNotes([note(2, 0.5)], q())).toEqual([]);
  });

  it("at 50 % applied twice converges on the grid line", () => {
    let notes = [note(1, 0.33)];
    notes = applied(notes, q({ strength: 0.5 }));
    expect(notes[0].start).toBeCloseTo(0.29, 6);
    notes = applied(notes, q({ strength: 0.5 }));
    expect(notes[0].start).toBeCloseTo(0.27, 6);
    for (let i = 0; i < 20; i++) notes = applied(notes, q({ strength: 0.5 }));
    expect(notes[0].start).toBeCloseTo(0.25, 5);
  });

  it("moves only notes inside the capture window", () => {
    // Window 20 % of a sixteenth = 0.05 beats around each line.
    const out = quantizeNotes([note(1, 0.27), note(2, 0.37), note(3, 0.46)], q({ window: 0.2 }));
    expect(out.map((n) => [n.id, n.start])).toEqual([
      [1, 0.25],
      [3, 0.5],
    ]);
  });

  it("swings the off-beat grid lines late", () => {
    const out = applied([note(1, 0.26), note(2, 0.24), note(3, 0.52)], q({ swing: 0.5 }));
    // Off-beat sixteenth at 0.25 + 0.125 = 0.375; on-beats stay.
    expect(out.map((n) => n.start)).toEqual([0.375, 0.375, 0.5]);
  });

  it("quantises ends without shrinking a note below the minimum", () => {
    const [a, b] = quantizeNotes([note(1, 0, 0.4), note(2, 1, 0.05)], q({ move: "both" }));
    expect(a).toMatchObject({ start: 0, length: 0.5 });
    // Its end rounds onto its start: it goes to the next line instead.
    expect(b).toMatchObject({ start: 1, length: 0.25 });
    const [c] = quantizeNotes([note(3, 1, 0.05)], q({ move: "ends", strength: 0.1, minLength: 0.1 }));
    expect(c.length).toBeGreaterThanOrEqual(0.1);
    for (const n of quantizeNotes([note(4, 0.01, 0.02), note(5, 0.2, 0.01)], q({ move: "ends", window: 0.1 }))) {
      expect(n.length).toBeGreaterThanOrEqual(MIN_LENGTH);
    }
  });

  it("ends only keeps starts", () => {
    const [a] = quantizeNotes([note(1, 0.1, 0.3)], q({ move: "ends" }));
    expect(a).toMatchObject({ start: 0.1, length: 0.4 });
  });

  it("fixed length sets every length and quantises starts", () => {
    const out = applied([note(1, 0.1, 1), note(2, 0.5, 0.1)], q({ move: "fixed", fixedLength: 0.5 }));
    expect(out.map((n) => [n.start, n.length])).toEqual([
      [0, 0.5],
      [0.5, 0.5],
    ]);
  });
});

describe("humanizeNotes", () => {
  const notes = [note(1, 1), note(2, 2, 0.5, 0.5), note(3, 3, 1, 1)];
  const s = { timing: 30, unit: "ticks" as const, velocity: 10, length: 20, seed: 7 };

  it("is the same for the same seed and different for another", () => {
    expect(humanizeNotes(notes, s, 120)).toEqual(humanizeNotes(notes, s, 120));
    expect(humanizeNotes(notes, { ...s, seed: 8 }, 120)).not.toEqual(humanizeNotes(notes, s, 120));
    // A note gets the same offsets whatever else is humanised with it.
    expect(humanizeNotes([notes[1]], s, 120)[0]).toEqual(humanizeNotes(notes, s, 120)[1]);
  });

  it("stays within the amounts and ranges", () => {
    for (let seed = 1; seed < 50; seed++) {
      humanizeNotes(notes, { ...s, seed }, 120).forEach((h, i) => {
        const n = notes[i];
        expect(Math.abs(h.start - n.start)).toBeLessThanOrEqual(30 / TICKS_PER_BEAT + 1e-9);
        expect(Math.abs(h.velocity - n.velocity)).toBeLessThanOrEqual(0.1 + 0.005);
        expect(h.velocity).toBeLessThanOrEqual(1);
        expect(Math.abs(h.length / n.length - 1)).toBeLessThanOrEqual(0.2 + 1e-6);
      });
    }
  });

  it("converts milliseconds with the tempo and never goes before 0", () => {
    // 50 ms at 120 bpm = 0.1 beats.
    const out = humanizeNotes([note(1, 0)], { timing: 50, unit: "ms", velocity: 0, length: 0, seed: 3 }, 120);
    expect(out[0].start).toBeGreaterThanOrEqual(0);
    expect(out[0].start).toBeLessThanOrEqual(0.1);
    expect(out[0].velocity).toBe(0.8);
  });

  it("has a deterministic generator in [0, 1)", () => {
    const a = seededRandom(42);
    const b = seededRandom(42);
    for (let i = 0; i < 100; i++) {
      const x = a();
      expect(x).toBe(b());
      expect(x).toBeGreaterThanOrEqual(0);
      expect(x).toBeLessThan(1);
    }
  });
});
