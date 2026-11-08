import { describe, expect, it } from "vitest";
import { nudgeTempo, songEndBeat, stepBar } from "./nudge";
import { globalShortcuts } from "./global";
import { parseCombo } from "./keys";

describe("transport nudges", () => {
  it("nudges tempo to one decimal, in range", () => {
    expect(nudgeTempo(120, 1)).toBe(121);
    expect(nudgeTempo(120, 0.1)).toBe(120.1);
    expect(nudgeTempo(120.1, 0.1)).toBe(120.2);
    expect(nudgeTempo(20, -1)).toBe(20);
    expect(nudgeTempo(999, 1)).toBe(999);
  });

  it("steps the playhead bar by bar", () => {
    expect(stepBar(0, 4, 1)).toBe(4);
    expect(stepBar(4, 4, 1)).toBe(8);
    expect(stepBar(5.5, 4, 1)).toBe(8);
    expect(stepBar(5.5, 4, -1)).toBe(4);
    expect(stepBar(4, 4, -1)).toBe(0);
    expect(stepBar(0, 4, -1)).toBe(0);
    expect(stepBar(7.9999999, 4, 1)).toBe(12);
    expect(stepBar(3, 3, -1)).toBe(0);
  });

  it("finds the song end", () => {
    expect(songEndBeat([], null)).toBe(0);
    expect(songEndBeat([{ start: 4, length: 8 }, { start: 0, length: 4 }], null)).toBe(12);
    expect(songEndBeat([{ start: 0, length: 4 }], [0, 16])).toBe(16);
  });
});

describe("global map", () => {
  it("binds every combo once", () => {
    const seen = new Map<string, string>();
    for (const d of globalShortcuts()) {
      for (const k of Array.isArray(d.keys) ? d.keys : [d.keys]) {
        const c = parseCombo(k);
        const id = `${c.ctrl}${c.shift}${c.alt}${c.key}`;
        expect(seen.get(id), `${k} bound to "${seen.get(id)}" and "${d.label}"`).toBeUndefined();
        seen.set(id, d.label);
      }
    }
    expect(seen.size).toBeGreaterThan(40);
  });
});
