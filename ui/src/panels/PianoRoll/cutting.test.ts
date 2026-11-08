import { describe, expect, it } from "vitest";
import type { Note } from "../../api/types";
import { crossingBeat, cutCommands, muteCommands, nextTouching, notesAlong, sliceAlong, sliceNote, toggleMuted } from "./cutting";
import { beatToX, pitchToY, type View } from "./geometry";

const note = (id: number, pitch: number, start: number, length: number, muted?: boolean): Note => ({ id, pitch, start, length, velocity: 0.6, ...(muted ? { muted } : {}) });

describe("scissors", () => {
  it("cuts a note in two at the snapped beat", () => {
    const cut = sliceNote(note(1, 60, 0, 2), 1.1, 0.25)!;
    expect(cut.update).toMatchObject({ id: 1, start: 0, length: 1 });
    expect(cut.add).toEqual({ pitch: 60, start: 1, length: 1, velocity: 0.6 });
    expect(cut.muted).toBe(false);
    // At (or snapped onto) an edge there is nothing to cut.
    expect(sliceNote(note(1, 60, 0, 2), 0.05, 0.25)).toBeNull();
    expect(sliceNote(note(1, 60, 0, 2), 1.95, 0.25)).toBeNull();
    expect(sliceNote(note(2, 60, 0, 1, true), 0.5, 0)!.muted).toBe(true);
  });

  it("finds where a line crosses a note's row", () => {
    const n = note(1, 60, 0, 4);
    // A vertical line at beat 2 from above the row to below it.
    expect(crossingBeat(n, { b0: 2, q0: 62, b1: 2, q1: 57 })).toBe(2);
    // A slanted line: through the row's centre (q = 59.5).
    expect(crossingBeat(n, { b0: 0, q0: 61.5, b1: 4, q1: 57.5 })).toBeCloseTo(2);
    // Ends inside the row: the middle of the part inside it.
    expect(crossingBeat(n, { b0: 1, q0: 62, b1: 1, q1: 59.8 })).toBe(1);
    // Misses: another row, or past the note's end.
    expect(crossingBeat(n, { b0: 2, q0: 65, b1: 2, q1: 61 })).toBeNull();
    expect(crossingBeat(n, { b0: 5, q0: 62, b1: 5, q1: 57 })).toBeNull();
    // Along the row: where it starts.
    expect(crossingBeat(n, { b0: 1.5, q0: 59.5, b1: 3, q1: 59.5 })).toBe(1.5);
  });

  it("cuts by folded rows when the view is folded", () => {
    // Fold: 36 is row 0, 60 row 1, 72 row 2; a line across rows 0..1 cuts 36 and 60, not 72.
    const rows = new Map([[36, 0], [60, 1], [72, 2]]);
    const notes = [note(1, 36, 0, 4), note(2, 60, 0, 4), note(3, 72, 0, 4)];
    const cuts = sliceAlong(notes, { b0: 2, q0: 0.9, b1: 2, q1: -1 }, 0.5, (p) => rows.get(p) ?? NaN);
    expect(cuts.map((c) => c.update.id)).toEqual([1, 2]);
  });

  it("cuts every note a line crosses, in one update + add batch", () => {
    const notes = [note(1, 60, 0, 4), note(2, 64, 0, 4), note(3, 72, 0, 4)];
    const cuts = sliceAlong(notes, { b0: 2.1, q0: 66, b1: 2.1, q1: 58 }, 0.5);
    expect(cuts.map((c) => c.update.id)).toEqual([1, 2]);
    expect(cutCommands(7, cuts)).toEqual([
      { type: "update_note", clip: 7, note: 1, length: 2 },
      { type: "update_note", clip: 7, note: 2, length: 2 },
      {
        type: "add_notes",
        clip: 7,
        notes: [
          { pitch: 60, start: 2, length: 2, velocity: 0.6 },
          { pitch: 64, start: 2, length: 2, velocity: 0.6 },
        ],
      },
    ]);
    expect(cutCommands(7, [])).toEqual([]);
  });
});

describe("glue and mute tools", () => {
  const v: View = { beatPx: 40, keyH: 10, scrollBeat: 0, topPitch: 72, width: 800, height: 400 };
  const mid = (n: Note) => [beatToX(n.start + n.length / 2, v), pitchToY(n.pitch, v) + 5] as const;

  it("finds the notes a drag passes over, in order", () => {
    const a = note(1, 60, 0, 1);
    const b = note(2, 60, 2, 1);
    const c = note(3, 62, 4, 1);
    const [x0, y0] = mid(a);
    const [x1, y1] = mid(b);
    expect(notesAlong([a, b, c], x0, y0, x1, y1, v).map((n) => n.id)).toEqual([1, 2]);
    expect(notesAlong([a, b, c], x1, y1, x0, y0, v).map((n) => n.id)).toEqual([2, 1]);
  });

  it("joins a note with the next same-pitch note it touches", () => {
    const a = note(1, 60, 0, 1);
    const notes = [a, note(2, 60, 1, 1), note(3, 60, 0.5, 0.25), note(4, 62, 1, 1), note(5, 60, 3, 1)];
    expect(nextTouching(notes, a)?.id).toBe(3);
    expect(nextTouching([a, note(5, 60, 3, 1)], a)).toBeNull();
  });

  it("toggles each note, at most two commands", () => {
    const t = toggleMuted([note(1, 60, 0, 1), note(2, 60, 1, 1, true), note(3, 62, 0, 1)]);
    expect(t).toEqual({ mute: [1, 3], unmute: [2] });
    expect(muteCommands(4, t)).toEqual([
      { type: "set_notes_muted", clip: 4, notes: [1, 3], muted: true },
      { type: "set_notes_muted", clip: 4, notes: [2], muted: false },
    ]);
    expect(muteCommands(4, { mute: [], unmute: [] })).toEqual([]);
  });
});
