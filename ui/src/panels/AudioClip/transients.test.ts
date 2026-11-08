import { describe, expect, it } from "vitest";
import { PAD } from "./geometry";
import { hitsKey, markerXs, parseHits, transientRequest } from "./transients";

describe("transients", () => {
  it("builds the request with a clamped, rounded sensitivity", () => {
    expect(transientRequest(3, 0.734)).toEqual({ clip: 3, sensitivity: 0.73 });
    expect(transientRequest(3, 2)).toEqual({ clip: 3, sensitivity: 1 });
    expect(transientRequest(3, NaN)).toEqual({ clip: 3, sensitivity: 0.5 });
  });
  it("turns song beats into clip-local hits inside the clip, in order", () => {
    const reply = {
      clip: 3,
      count: 4,
      transients: [
        { at_seconds: 1, beat: 10, at: "3.3", strength: 0.4 },
        { at_seconds: 0, beat: 8, at: "3.1", strength: 1.2 },
        { at_seconds: 9, beat: 30, at: "8.3", strength: 1 },
        { beat: "x" },
      ],
    };
    expect(parseHits(reply, 8, 4)).toEqual([
      { beat: 0, strength: 1 },
      { beat: 2, strength: 0.4 },
    ]);
    expect(parseHits(null, 0, 4)).toEqual([]);
  });
  it("places markers in view only", () => {
    const view = { pxPerBeat: 10, scrollBeat: 0, width: 100, height: 50 };
    const xs = markerXs([{ beat: 0, strength: 1 }, { beat: 2, strength: 0.5 }, { beat: 20, strength: 1 }], view);
    expect(xs).toEqual([
      { x: PAD + 0.5, strength: 1 },
      { x: PAD + 20.5, strength: 0.5 },
    ]);
  });
  it("keys on the clip's content and place", () => {
    const c = { id: 1, start: 0, length: 4, content: { type: "midi" as const, notes: [] } };
    expect(hitsKey(c)).toBe(hitsKey({ ...c }));
    expect(hitsKey(c)).not.toBe(hitsKey({ ...c, start: 1 }));
  });
});
