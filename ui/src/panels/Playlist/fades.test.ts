import { describe, expect, it } from "vitest";
import type { AudioClipProps, Clip } from "../../api/types";
import { DEFAULT_PROPS, fadeCommand } from "../AudioClip/geometry";
import { crossfades, fadeDrag, hitFadeHandle, overlapsByIndex, playedFades, shapeColumns, type Placed } from "./fades";
import type { View } from "./geometry";

const audio = (id: number, start: number, length: number, fadeIn = 0, fadeOut = 0, props?: Partial<AudioClipProps>): Clip => ({
  id,
  track: 1,
  name: `a${id}`,
  start,
  length,
  content: {
    type: "audio",
    source: "s.wav",
    offset_seconds: 0,
    gain_db: 0,
    fade_in_beats: fadeIn,
    fade_out_beats: fadeOut,
    props: props && { ...DEFAULT_PROPS, ...props },
  },
});
const midi = (id: number, start: number, length: number): Clip => ({ id, track: 1, name: "m", start, length, content: { type: "midi", notes: [] } });

// 10 px per beat, one lane 54 px tall: clip rects are at y 1..53.
const view: View = { pxPerBeat: 10, scrollX: 0, scrollY: 0, trackH: 54 };
const rowOf = () => 0;
const placed = (c: Clip, row = 0): Placed => ({ clip: c, start: c.start, length: c.length, row });

describe("hitFadeHandle", () => {
  const c = audio(1, 0, 8, 2, 0); // x 0..80, fade-in handle at x 20, fade-out at the right corner
  it("finds the fade-in handle at the fade's end and the fade-out at the corner", () => {
    expect(hitFadeHandle([c], rowOf, 20, 3, view)).toEqual({ clip: c, edge: "in" });
    expect(hitFadeHandle([c], rowOf, 78, 3, view)).toEqual({ clip: c, edge: "out" });
  });
  it("misses below the top strip, between handles and on MIDI or narrow clips", () => {
    expect(hitFadeHandle([c], rowOf, 20, 30, view)).toBeNull();
    expect(hitFadeHandle([c], rowOf, 50, 3, view)).toBeNull();
    expect(hitFadeHandle([midi(2, 0, 8)], rowOf, 2, 3, view)).toBeNull();
    expect(hitFadeHandle([audio(3, 0, 2)], rowOf, 2, 3, view)).toBeNull();
  });
});

describe("fadeDrag", () => {
  const c = audio(1, 4, 8, 1, 3);
  it("measures from the clip's start (in) or end (out)", () => {
    expect(fadeDrag(c, "in", 6)).toBe(2);
    expect(fadeDrag(c, "out", 10)).toBe(2);
  });
  it("clamps to 0..(length - the other fade)", () => {
    expect(fadeDrag(c, "in", 2)).toBe(0);
    expect(fadeDrag(c, "in", 20)).toBe(5);
    expect(fadeDrag(c, "out", 0)).toBe(7);
    expect(fadeDrag(c, "out", 30)).toBe(0);
  });
  it("commits one set_audio_clip with that fade", () => {
    expect(fadeCommand(1, "in", 2)).toEqual({ type: "set_audio_clip", clip: 1, fade_in_beats: 2 });
    expect(fadeCommand(1, "out", 0.5)).toEqual({ type: "set_audio_clip", clip: 1, fade_out_beats: 0.5 });
  });
});

describe("crossfades", () => {
  it("covers a later clip's start up to the earlier one's end, per lane", () => {
    const items = [placed(audio(1, 0, 8)), placed(audio(2, 6, 8)), placed(audio(3, 7, 8), 1)];
    expect(crossfades(items)).toEqual([{ row: 0, start: 6, end: 8, a: 0, b: 1 }]);
  });
  it("skips clips inside another, touching clips, ghosts and MIDI", () => {
    expect(crossfades([placed(audio(1, 0, 8)), placed(audio(2, 2, 4))])).toEqual([]);
    expect(crossfades([placed(audio(1, 0, 4)), placed(audio(2, 4, 4))])).toEqual([]);
    expect(crossfades([{ ...placed(audio(1, 0, 8)), ghost: true }, placed(audio(2, 6, 8))])).toEqual([]);
    expect(crossfades([placed(midi(1, 0, 8)), placed(audio(2, 6, 8))])).toEqual([]);
  });
  it("grows the fades over the overlap, equal power unless a curve was set", () => {
    const a = audio(1, 0, 8, 0, 0.5);
    const b = audio(2, 6, 8, 0, 0, { fade_in_curve: "s_curve" });
    const o = overlapsByIndex(crossfades([placed(a), placed(b)]));
    expect(o.get(0)).toEqual({ in: 0, out: 2 });
    const fa = playedFades(a.content as never, o.get(0));
    expect(fa).toMatchObject({ outBeats: 2, outCurve: "equal_power", inBeats: 0 });
    expect(playedFades(b.content as never, o.get(1))).toMatchObject({ inBeats: 2, inCurve: "s_curve" });
    // A fade already longer than the overlap is kept as it is.
    expect(playedFades(audio(3, 0, 8, 0, 4).content as never, { in: 0, out: 2 })).toMatchObject({ outBeats: 4, outCurve: "linear" });
  });
});

describe("shapeColumns", () => {
  it("applies gain, envelope and fades", () => {
    const fades = { inBeats: 1, outBeats: 0, inCurve: "linear" as const, outCurve: "linear" as const };
    const cols = [
      { x: 0, lo: -0.5, hi: 0.5 },
      { x: 50, lo: -0.5, hi: 0.5 },
    ];
    const s = { gain: 2, fades, length: 8, pxPerBeat: 10, offsetSeconds: 0, secondsPerPx: 0.1 };
    const out = shapeColumns(cols, s, 1);
    expect(out[0].hi).toBeCloseTo(2 * 0.5 * 0.05); // 0.05 of the way into the fade-in
    expect(out[1].hi).toBe(1);
    const env = shapeColumns(cols, { ...s, gain: 1, envelope: [{ seconds: 0, db: -6.0206 }] }, 1);
    expect(env[1].hi).toBeCloseTo(0.25, 3);
  });
});
