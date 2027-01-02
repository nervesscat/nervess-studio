import { describe, expect, it } from "vitest";
import { extendStroke } from "./useStepPaint";
import type { Clip, ParamInfo } from "../../../api/types";
import { faceFor, FACE_HINTS } from "./detect";
import { barLength, meterRuns } from "../../../lib/meter";
import { accentStep, clearRow, drumLayout, newPattern, padRow, pageSteps, paintSteps, patternClip, playStep, stepCount, toggleStep } from "./steps";

const p = (id: string, name: string, group: string): ParamInfo => ({ id, name, group, min: 0, max: 1, default: 0.5, unit: "normal", choices: [] });
const kit = [
  p("kick_tune", "Tune", "Kick"), p("kick_decay", "Decay", "Kick"), p("kick_level", "Level", "Kick"),
  p("snare_tune", "Tune", "Snare"), p("snare_level", "Level", "Snare"),
  p("model", "Model", "Kit"), p("gain", "Gain", ""),
];
const pads = { Kick: [36, 35], Snare: [38, 40] };
const clip = (notes: { id: number; pitch: number; start: number; velocity?: number }[], extra: Partial<Clip> = {}): Clip => ({
  id: 7, track: 1, name: "Pattern", start: 8, length: 4,
  content: { type: "midi", notes: notes.map((n) => ({ length: 0.25, velocity: 0.8, ...n })) }, ...extra,
});

describe("drum face model", () => {
  it("pads come from the param groups, globals are the rest", () => {
    const l = drumLayout(kit, pads);
    expect(l.pads.map((x) => [x.name, x.note])).toEqual([["Kick", 36], ["Snare", 38]]);
    expect(l.globals.map((x) => x.id)).toEqual(["model", "gain"]);
  });

  it("the drum machine gets the drum face only through its hint", () => {
    const info = { kind: "synth.drums", name: "Drums", role: "instrument" as const, category: "", description: "", params: kit };
    expect(faceFor(info)?.face).toBe("drums");
    expect(faceFor({ ...info, kind: "synth.other" })).toBeNull();
    expect(Object.keys(FACE_HINTS["synth.drums"].pads ?? {})).toContain("Closed Hat");
    expect(faceFor({ ...info, kind: "synth.drumkit" })?.face).toBe("drums");
  });

  it("the drum sampler's 16 pads play GM notes 36..51", () => {
    const params = [p("p1_tune", "Tune", "Pad 1"), p("p1_level", "Level", "Pad 1"), p("p16_tune", "Tune", "Pad 16"), p("gain", "Gain", "")];
    const info = { kind: "synth.drumsampler", name: "Drum Sampler", role: "instrument" as const, category: "", description: "", params };
    expect(faceFor(info)?.face).toBe("pads");
    const l = drumLayout(params, FACE_HINTS["synth.drumsampler"].pads);
    expect(l.pads.map((x) => [x.name, x.note])).toEqual([["Pad 1", 36], ["Pad 16", 51]]);
  });

  it("rows show aliases and velocity per step", () => {
    const [kick] = drumLayout(kit, pads).pads;
    const c = clip([{ id: 1, pitch: 36, start: 0 }, { id: 2, pitch: 35, start: 1.01, velocity: 1 }, { id: 3, pitch: 38, start: 0.5 }]);
    const row = padRow(c, kick, stepCount(c));
    expect(row).toHaveLength(16);
    expect(row[0]).toBeCloseTo(0.8);
    expect(row[4]).toBe(1);
    expect(row[2]).toBe(0);
  });

  it("a click writes the pad's note, a second click clears it", () => {
    const [kick] = drumLayout(kit, pads).pads;
    expect(toggleStep(clip([]), kick, 3)).toEqual({ type: "add_notes", clip: 7, notes: [{ pitch: 36, start: 0.75, length: 0.25, velocity: 0.8 }] });
    expect(toggleStep(clip([{ id: 4, pitch: 35, start: 0.75 }]), kick, 3)).toEqual({ type: "remove_notes", clip: 7, notes: [4] });
  });

  it("a drag along a row fills its empty steps, or wipes what is on them", () => {
    const [kick] = drumLayout(kit, pads).pads;
    const c = clip([{ id: 1, pitch: 36, start: 0.25 }]);
    expect(paintSteps(c, kick, [0, 1, 2], true)).toMatchObject({ type: "add_notes", clip: 7, notes: [{ pitch: 36, start: 0 }, { pitch: 36, start: 0.5 }] });
    expect(paintSteps(c, kick, [0, 1, 2], false)).toEqual({ type: "remove_notes", clip: 7, notes: [1] });
    expect(paintSteps(c, kick, [1], true)).toBeNull();
    // A fast pointer skips steps: they join all the same, either way along the row.
    const stroke = extendStroke({ row: 0, on: true, accent: false, steps: [4] }, 7);
    expect(stroke.steps).toEqual([4, 5, 6, 7]);
    expect(extendStroke(stroke, 2).steps).toEqual([4, 5, 6, 7, 3, 2]);
  });

  it("accent toggles velocity; clear removes one page of a row", () => {
    const [kick] = drumLayout(kit, pads).pads;
    const c = clip([{ id: 1, pitch: 36, start: 0 }, { id: 2, pitch: 36, start: 4 }, { id: 3, pitch: 38, start: 0 }], { length: 8 });
    expect(accentStep(c, kick, 0)).toEqual([{ type: "update_note", clip: 7, note: 1, velocity: 1 }]);
    expect(clearRow(c, kick, 0, 16)).toEqual({ type: "remove_notes", clip: 7, notes: [1] });
    expect(stepCount(c)).toBe(32);
  });

  it("finds the pattern clip, a place for a new one and the playing step", () => {
    const a = clip([], { id: 1, start: 4 });
    const b = clip([], { id: 2, start: 0 });
    const other = clip([], { id: 3, track: 2 });
    expect(patternClip([a, b, other], 1, null)?.id).toBe(2);
    expect(patternClip([a, b, other], 1, 1)?.id).toBe(1);
    expect(patternClip([a, b, other], 1, 3)?.id).toBe(2);
    const four = meterRuns([4, 4]);
    expect(newPattern([a, b], 1, four)).toEqual({ start: 8, length: 4 });
    expect(newPattern([], 1, four)).toEqual({ start: 0, length: 4 });
    expect(playStep(a, 4.6)).toBe(2);
    expect(playStep(a, 3)).toBe(-1);
  });

  it("a page is a bar of the song's meter, and no step is offered past the clip's end", () => {
    const seven = meterRuns([7, 8], [{ beat: 7, numerator: 3, denominator: 4 }]);
    expect(pageSteps(barLength(seven, 0))).toBe(14);
    expect(pageSteps(barLength(seven, 7))).toBe(12);
    expect(stepCount(clip([], { length: 3.5 }))).toBe(14);
    // A new pattern is a bar of the meter where it goes.
    expect(newPattern([], 1, seven)).toEqual({ start: 0, length: 3.5 });
    expect(newPattern([clip([], { start: 0, length: 9 })], 1, seven)).toEqual({ start: 10, length: 3 });
  });
});
