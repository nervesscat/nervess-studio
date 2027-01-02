import { describe, expect, it } from "vitest";
import type { Clip, Note, Project } from "../../api/types";
import { chop, chordPitches, foldToScale, glue, ghostNotes, humanise, invertSelection, legato, reverse, selectPitch, velocityRamp } from "./tools";

const note = (id: number, pitch: number, start: number, length: number): Note => ({ id, pitch, start, length, velocity: 0.5 });

describe("note functions", () => {
  it("stamps chords inside 0..127", () => {
    expect(chordPitches(60, "Major")).toEqual([60, 64, 67]);
    expect(chordPitches(120, "Octave")).toEqual([120]);
  });

  it("a chord whose notes start a hair apart is held to the next one, not to its own notes", () => {
    const out = legato([note(1, 60, 0.002, 0.5), note(2, 64, 0, 0.5), note(3, 67, 0.02, 0.5), note(4, 62, 1.998, 0.5), note(5, 65, 2.01, 0.5)]);
    expect(out.map((n) => n.length)).toEqual([1.996, 1.998, 1.978, 0.5, 0.5]);
  });

  it("makes notes legato, chords sharing the next start", () => {
    const out = legato([note(1, 60, 0, 0.25), note(2, 64, 0, 0.25), note(3, 62, 2, 0.5)]);
    expect(out.map((n) => n.length)).toEqual([2, 2, 0.5]);
  });

  it("reverses within the span", () => {
    expect(reverse([note(1, 60, 0, 1), note(2, 62, 3, 1)]).map((n) => n.start)).toEqual([3, 0]);
  });

  it("folds to the nearest scale note", () => {
    expect(foldToScale([note(1, 61, 0, 1), note(2, 66, 0, 1)], 0, "Major").map((n) => n.pitch)).toEqual([60, 65]);
  });

  it("humanises within bounds", () => {
    const out = humanise([note(1, 60, 0, 1)], 0.1, 0.2, () => 0);
    expect(out[0].start).toBe(0);
    expect(out[0].velocity).toBeCloseTo(0.3);
  });

  it("shows the track's other overlapping clips as ghosts in this clip's time", () => {
    const clip = { id: 1, track: 1, start: 4, length: 4, content: { type: "midi", notes: [] } } as unknown as Clip;
    const other = { id: 2, track: 1, start: 2, length: 4, content: { type: "midi", notes: [note(9, 50, 3, 1), note(8, 50, 0, 1)] } };
    const elsewhere = { ...other, id: 3, track: 2 };
    const project = { clips: [clip, other, elsewhere] } as unknown as Project;
    expect(ghostNotes(project, clip)).toEqual([{ ...note(9, 50, 1, 1) }]);
  });
});

describe("selection and velocity ramps", () => {
  const ns = [note(1, 60, 0, 1), note(2, 62, 1, 1), note(3, 60, 2, 1), note(4, 64, 4, 1)];

  it("selects a pitch's notes, keeping a base", () => {
    expect([...selectPitch(ns, 60)]).toEqual([1, 3]);
    expect([...selectPitch(ns, 60, new Set([4]))].sort()).toEqual([1, 3, 4]);
  });

  it("inverts the selection", () => {
    expect([...invertSelection(ns, new Set([1, 4]))]).toEqual([2, 3]);
  });

  it("ramps crossed notes along the line, either direction, inside 0.01..1", () => {
    expect(velocityRamp(ns, 0, 0.2, 2, 1).map((n) => [n.id, n.velocity])).toEqual([
      [1, 0.2],
      [2, 0.6],
      [3, 1],
    ]);
    expect(velocityRamp(ns, 2, 1, 0, 0.2).map((n) => n.velocity)).toEqual([0.2, 0.6, 1]);
    expect(velocityRamp(ns, 0, -1, 4, 2).map((n) => n.velocity)).toEqual([0.01, 0.01, 1]);
  });

  it("ramps only the selection when there is one, skipping unchanged notes", () => {
    expect(velocityRamp(ns, 0, 0.5, 4, 0.9, new Set([2, 4])).map((n) => [n.id, n.velocity])).toEqual([
      [2, 0.6],
      [4, 0.9],
    ]);
    expect(velocityRamp(ns, 0, 0.5, 4, 0.5)).toEqual([]);
  });
});

describe("glue and chop", () => {
  it("glues touching and overlapping notes of a pitch, keeping the first velocity", () => {
    const loud = { ...note(2, 60, 1, 1), velocity: 0.9 };
    const ns = [note(3, 60, 1.5, 1), loud, note(1, 60, 0, 1), note(4, 60, 4, 1), note(5, 62, 2.5, 1)];
    expect(glue(ns)).toEqual({ update: [note(1, 60, 0, 2.5)], remove: [2, 3], add: [] });
  });

  it("leaves apart notes and other pitches alone", () => {
    expect(glue([note(1, 60, 0, 1), note(2, 61, 1, 1), note(3, 60, 1.5, 1)])).toEqual({ update: [], remove: [], add: [] });
  });

  it("chops into grid-length pieces, the last keeping the remainder", () => {
    const out = chop([{ ...note(1, 60, 1, 1.1), velocity: 0.7 }, note(2, 64, 0, 0.5)], 0.5);
    expect(out.update).toEqual([{ ...note(1, 60, 1, 0.5), velocity: 0.7 }]);
    expect(out.remove).toEqual([]);
    expect(out.add).toEqual([
      { pitch: 60, start: 1.5, length: 0.5, velocity: 0.7 },
      { pitch: 60, start: 2, length: 0.1, velocity: 0.7 },
    ]);
  });
});
