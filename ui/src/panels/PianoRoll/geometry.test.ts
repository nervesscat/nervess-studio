import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import {
  barsText, parseBars,
  beatToX, clampShift, clampTranspose, gridOf, hitNote, inScale, KEYS_W, notesInRect, parsePitch, pitchName, pitchToY,
  quantise, RULER_H, swingRound, snapFloor, snapRound, xToBeat, yToPitch, clampView, noteUpdates, overlayCaughtUp, type View,
} from "./geometry";

const view: View = { beatPx: 40, keyH: 10, scrollBeat: 0, topPitch: 72, width: 800, height: 400 };
const note = (id: number, pitch: number, start: number, length: number): Note => ({ id, pitch, start, length, velocity: 0.8 });

describe("coordinates", () => {
  it("maps beats and pitches to pixels and back", () => {
    expect(beatToX(2, view)).toBe(KEYS_W + 80);
    expect(xToBeat(beatToX(3.25, view), view)).toBeCloseTo(3.25);
    expect(pitchToY(72, view)).toBe(RULER_H);
    expect(yToPitch(RULER_H + 1, view)).toBe(72);
    expect(yToPitch(RULER_H + 10.5, view)).toBe(71);
    const scrolled = { ...view, topPitch: 71.5 };
    expect(yToPitch(pitchToY(60, scrolled) + 5, scrolled)).toBe(60);
  });
});

describe("hit-testing", () => {
  const notes = [note(1, 70, 0, 1), note(2, 70, 2, 0.25)];
  const y = pitchToY(70, view) + 5;

  it("finds the body and the resize edge", () => {
    expect(hitNote(notes, beatToX(0.5, view), y, view)).toMatchObject({ note: { id: 1 }, zone: "body" });
    expect(hitNote(notes, beatToX(1, view) - 2, y, view)).toMatchObject({ note: { id: 1 }, zone: "end" });
    expect(hitNote(notes, beatToX(1.5, view), y, view)).toBeNull();
    expect(hitNote(notes, beatToX(0.5, view), y + 10, view)).toBeNull();
  });

  it("keeps a body zone on short notes", () => {
    // 0.25 beats = 10 px: the edge zone shrinks to a third.
    expect(hitNote(notes, beatToX(2, view) + 2, y, view)?.zone).toBe("body");
    expect(hitNote(notes, beatToX(2.25, view) - 1, y, view)?.zone).toBe("end");
  });

  it("selects with a marquee in any direction", () => {
    const r = { x0: beatToX(2.5, view), y0: pitchToY(69, view), x1: beatToX(0.5, view), y1: pitchToY(71, view) };
    expect(notesInRect(notes, r, view)).toEqual([1, 2]);
    expect(notesInRect(notes, { ...r, x1: beatToX(1.5, view) }, view)).toEqual([2]);
  });
});

describe("snapping and edits", () => {
  it("snaps to the grid, a bar from the time signature, or not at all", () => {
    expect(snapRound(1.13, 0.25)).toBe(1.25);
    expect(snapFloor(1.24, 0.25)).toBe(1);
    expect(snapRound(1.13, 0)).toBe(1.13);
    expect(snapRound(0.34, 1 / 3)).toBeCloseTo(1 / 3, 5);
    expect(gridOf(-1, [3, 4])).toBe(3);
    expect(gridOf(-1, [6, 8])).toBe(3);
    expect(gridOf(0.5, [4, 4])).toBe(0.5);
  });

  it("quantises starts (and ends if asked), returning only what moves", () => {
    const q = quantise([note(1, 60, 0.1, 0.9), note(2, 60, 1, 1)], 0.5, true);
    expect(q).toEqual([{ ...note(1, 60, 0, 1), velocity: 0.8 }]);
    expect(quantise([note(1, 60, 0.1, 1)], 0)).toEqual([]);
  });

  it("moves notes only the strength's share of the way to the grid", () => {
    const [n] = quantise([note(1, 60, 0.2, 1)], 0.5, false, { strength: 0.5 });
    expect(n.start).toBeCloseTo(0.1);
    expect(n.length).toBe(1);
    expect(quantise([note(1, 60, 0.2, 1)], 0.5, false, { strength: 0 })).toEqual([]);
    expect(quantise([note(1, 60, 0.2, 1)], 0.5)[0].start).toBe(0);
  });

  it("swings the off-beat grid steps late and leaves the on-beats", () => {
    expect(swingRound(0.55, 0.5, 0.5)).toBe(0.75);
    expect(swingRound(1.05, 0.5, 0.5)).toBe(1);
    expect(swingRound(0.3, 0.5, 0)).toBe(0.5);
    const q = quantise([note(1, 60, 0.5, 0.25), note(2, 60, 1, 0.5)], 0.5, false, { swing: 0.5 });
    expect(q).toEqual([note(1, 60, 0.75, 0.25)]);
    // Swing is capped at 75% of a step.
    expect(quantise([note(1, 60, 0.5, 0.25)], 0.5, false, { swing: 2 })[0].start).toBe(0.875);
  });

  it("clamps transposition and shifts so the group stays in range", () => {
    const group = [note(1, 120, 1, 1), note(2, 124, 2, 1)];
    expect(clampTranspose(group, 12)).toBe(3);
    expect(clampTranspose([note(1, 2, 0, 1)], -12)).toBe(-2);
    expect(clampShift(group, -4)).toBe(-1);
  });

  it("names keys and knows scales", () => {
    expect(pitchName(60)).toBe("C4");
    expect(pitchName(69)).toBe("A4");
    for (const p of [0, 40, 60, 61, 127]) expect(parsePitch(pitchName(p))).toBe(p);
    expect([parsePitch("bb3"), parsePitch("60"), parsePitch("E 2")]).toEqual([58, 60, 40]);
    expect(parsePitch("H2")).toBeNaN();
    expect(inScale(61, 0, "Major")).toBe(false);
    expect(inScale(62, 2, "Minor")).toBe(true);
    expect(inScale(61, 0, "Chromatic")).toBe(true);
  });
});

describe("view and commands", () => {
  it("keeps the view in range", () => {
    const v = clampView({ ...view, topPitch: 200, scrollBeat: -3 });
    expect(v.topPitch).toBe(127);
    expect(v.scrollBeat).toBe(0);
    // 400 px - ruler - velocity lane = 316 px of 10 px rows: the top cannot go below ~30.6.
    expect(clampView({ ...view, topPitch: 2 }).topPitch).toBeCloseTo(30.6, 1);
  });

  it("sends only the fields that changed", () => {
    const before = [note(1, 60, 0, 1), note(2, 62, 1, 1)];
    const after = [{ ...before[0], pitch: 61 }, before[1]];
    expect(noteUpdates(5, before, after)).toEqual([{ type: "update_note", clip: 5, note: 1, pitch: 61 }]);
  });
});

describe("overlayCaughtUp", () => {
  const held = (...ns: Note[]) => new Map(ns.map((n) => [n.id, n]));
  it("holds the preview until the studio's notes include it", () => {
    const preview = held(note(1, 77, 2.25, 1));
    // A project for the edit before (65 at beat 2) has not caught up: keep the preview.
    expect(overlayCaughtUp(preview, [note(1, 65, 2, 1)])).toBe(false);
    expect(overlayCaughtUp(preview, [note(1, 77, 2, 1)])).toBe(false);
    expect(overlayCaughtUp(preview, [note(1, 77, 2.25, 1), note(2, 60, 0, 1)])).toBe(true);
  });
  it("ignores vanished notes and notes still being added", () => {
    expect(overlayCaughtUp(held(note(1, 60, 0, 1)), [])).toBe(true);
    expect(overlayCaughtUp(held(note(-1, 60, 0, 1)), [note(3, 62, 0, 1)])).toBe(true);
    // The studio stores velocity as f32: a rounding difference still counts as caught up.
    expect(overlayCaughtUp(held(note(1, 60, 0, 1)), [{ ...note(1, 60, 0, 1), velocity: 0.800000011920929 }])).toBe(true);
  });

  it("reads a clip length the way it is shown, in bars", () => {
    expect([parseBars("4", 4), parseBars("4 bars", 4), parseBars("1:2.5", 4), parseBars("6 beats", 4), parseBars("2", 3)]).toEqual([16, 16, 6.5, 6, 6]);
    for (const b of [0.25, 4, 6.5, 32]) expect(parseBars(barsText(b, 4), 4)).toBe(b);
    expect(parseBars("long", 4)).toBeNaN();
  });

  it("counts quarters in a bar of 7/8 from the bar line", () => {
    expect([0.4, 2.9, 3.2, 3.4, 3.9, 4.6].map((b) => snapRound(b, 1, 3.5))).toEqual([0, 3, 3, 3.5, 3.5, 4.5]);
    expect([3.4, 3.6, 4.6].map((b) => snapFloor(b, 1, 3.5))).toEqual([3, 3.5, 4.5]);
    // Sixteenths divide the bar: as ever.
    expect(snapRound(3.6, 0.25, 3.5)).toBe(3.5);
    expect(snapRound(3.2, 1, 4)).toBe(3);
  });
});
