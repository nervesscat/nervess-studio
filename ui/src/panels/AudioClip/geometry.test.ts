import { describe, expect, it } from "vitest";
import type { FadeCurve } from "../../api/types";
import * as g from "./geometry";

const view: g.View = { pxPerBeat: 100, scrollBeat: 0, width: 824, height: 218 };
const map: g.LineMap = { view, offsetSeconds: 1, bpm: 120, gainDb: 0 };

describe("fade curves", () => {
  it("match studio_core::FadeCurve::gain and stay in 0..1", () => {
    const want: Record<FadeCurve, (x: number) => number> = {
      linear: (x) => x,
      equal_power: (x) => Math.sin((x * Math.PI) / 2),
      exponential: (x) => x * x,
      logarithmic: (x) => 1 - (1 - x) * (1 - x),
      s_curve: (x) => 0.5 - 0.5 * Math.cos(Math.PI * x),
    };
    for (const { value } of g.FADE_CURVES) {
      expect(g.curveGain(value, 0)).toBeCloseTo(0);
      expect(g.curveGain(value, 1)).toBeCloseTo(1);
      for (const x of [0.1, 0.25, 0.5, 0.9]) expect(g.curveGain(value, x)).toBeCloseTo(want[value](x), 6);
      expect(g.curveGain(value, -1)).toBe(g.curveGain(value, 0));
      expect(g.curveGain(value, 2)).toBe(g.curveGain(value, 1));
    }
  });

  it("fade the clip's start and end, the fade-out mirrored", () => {
    const f: g.Fades = { inBeats: 2, outBeats: 2, inCurve: "exponential", outCurve: "exponential" };
    expect(g.fadeGain(f, 0, 8)).toBe(0);
    expect(g.fadeGain(f, 1, 8)).toBeCloseTo(0.25);
    expect(g.fadeGain(f, 4, 8)).toBe(1);
    expect(g.fadeGain(f, 7, 8)).toBeCloseTo(0.25);
  });

  it("a dragged handle clamps to the clip and the other fade", () => {
    expect(g.dragFade("in", 3, 8, 2)).toBe(3);
    expect(g.dragFade("in", -1, 8, 2)).toBe(0);
    expect(g.dragFade("in", 12, 8, 2)).toBe(6);
    // Fade-out: measured back from the end.
    expect(g.dragFade("out", 5, 8, 0)).toBe(3);
    expect(g.dragFade("out", -4, 8, 1)).toBe(7);
    expect(g.dragFade("out", 9, 8, 1)).toBe(0);
  });
});

describe("view and gain lane", () => {
  it("maps beats to px and back, and fits the clip", () => {
    expect(g.xToBeat(g.beatToX(3.5, view), view)).toBeCloseTo(3.5);
    const fit = g.fitView(8, 824, 200);
    expect(g.beatToX(0, fit)).toBe(g.PAD);
    expect(g.beatToX(8, fit)).toBeCloseTo(824 - g.PAD);
  });

  it("zooms around the pointer", () => {
    const z = g.zoomAt(view, 2, 312, 8);
    expect(z.pxPerBeat).toBe(200);
    expect(g.xToBeat(312, z)).toBeCloseTo(g.xToBeat(312, view));
  });

  it("dB and lane position invert, unity at 0.7", () => {
    expect(g.dbToLane(0)).toBeCloseTo(0.7);
    for (const db of [-48, -12, -3, 0, 6, 20]) expect(g.laneToDb(g.dbToLane(db))).toBeCloseTo(db);
    expect(g.yToDb(g.dbToY(-6, view), view)).toBeCloseTo(-6);
    expect(g.dbToY(6, view)).toBeLessThan(g.dbToY(0, view));
  });
});

describe("gain envelope", () => {
  const pts = [
    { seconds: 1, db: 0 },
    { seconds: 2, db: -12 },
  ];

  it("interpolates linearly and holds outside, as Rust does", () => {
    expect(g.envelopeDb([], 3)).toBe(0);
    expect(g.envelopeDb(pts, 0)).toBe(0);
    expect(g.envelopeDb(pts, 1.5)).toBeCloseTo(-6);
    expect(g.envelopeDb(pts, 9)).toBe(-12);
  });

  it("adds a point in order and builds one command", () => {
    const { points, index } = g.addPoint(pts, { seconds: 1.5, db: -6.04 });
    expect(index).toBe(1);
    expect(points.map((p) => p.seconds)).toEqual([1, 1.5, 2]);
    expect(points[1].db).toBe(-6);
    expect(g.envelopeCommand(7, points)).toEqual({ type: "set_clip_gain_envelope", clip: 7, points });
    expect(g.addPoint(pts, { seconds: 5, db: 0 }).index).toBe(2);
  });

  it("moves a point between its neighbours and inside the clip", () => {
    const three = g.addPoint(pts, { seconds: 1.5, db: 0 }).points;
    const moved = g.movePoint(three, 1, { seconds: 4, db: 3 }, 1, 3);
    expect(moved.map((p) => p.seconds)).toEqual([1, 2, 2]);
    expect(moved[1].db).toBe(3);
    expect(g.movePoint(pts, 0, { seconds: -5, db: 0 }, 0.5, 3)[0].seconds).toBe(0.5);
    expect(g.removePoint(three, 1)).toEqual(pts);
  });

  it("hit-tests points and the line in canvas px", () => {
    // Content second 2 is clip beat 2 at 120 bpm with offset 1 s.
    const x = g.pointX(pts[1], map);
    expect(x).toBeCloseTo(g.beatToX(2, view));
    expect(g.hitPoint(pts, x + 2, g.pointY(pts[1], map) - 2, map)).toBe(1);
    expect(g.hitPoint(pts, x + 30, g.pointY(pts[1], map), map)).toBe(-1);
    const mid = g.beatToX(1, view);
    expect(g.onLine(pts, mid, g.dbToY(-6, view) + 3, map)).toBe(true);
    expect(g.onLine(pts, mid, g.dbToY(0, view), map)).toBe(false);
  });
});

describe("commands", () => {
  it("sets fades, gain and props", () => {
    expect(g.fadeCommand(3, "in", 1.5)).toEqual({ type: "set_audio_clip", clip: 3, fade_in_beats: 1.5 });
    expect(g.fadeCommand(3, "out", 2)).toEqual({ type: "set_audio_clip", clip: 3, fade_out_beats: 2 });
    expect(g.gainCommand(3, -3.04)).toEqual({ type: "set_audio_clip", clip: 3, gain_db: -3 });
    expect(g.propsCommand(3, { reversed: true })).toEqual({ type: "set_audio_clip_props", clip: 3, reversed: true });
  });

  it("sets normalize's mode and levels in one command, the levels clamped to -60..0", () => {
    expect(g.propsCommand(3, { normalize_mode: "lufs", normalize_loudness_db: -14 })).toEqual({
      type: "set_audio_clip_props",
      clip: 3,
      normalize_mode: "lufs",
      normalize_loudness_db: -14,
    });
    expect(g.propsCommand(3, { normalize_mode: "rms" })).toEqual({ type: "set_audio_clip_props", clip: 3, normalize_mode: "rms" });
    expect(g.propsCommand(3, { normalize_peak_db: -1.04 })).toEqual({ type: "set_audio_clip_props", clip: 3, normalize_peak_db: -1 });
    expect(g.propsCommand(3, { normalize_loudness_db: -200 })).toMatchObject({ normalize_loudness_db: -60 });
    expect(g.propsCommand(3, { normalize_peak_db: 6 })).toMatchObject({ normalize_peak_db: 0 });
    expect(g.propsCommand(3, { normalize_peak_db: -Infinity })).toMatchObject({ normalize_peak_db: -60 });
    expect(Object.is(g.tidyNormalizeDb(-0.01), 0)).toBe(true);
  });

  it("defaults normalize to peak at 0 dB, with a -18 loudness target", () => {
    expect(g.DEFAULT_PROPS).toMatchObject({ normalize_mode: "peak", normalize_peak_db: 0, normalize_loudness_db: -18 });
    expect(g.NORMALIZE_MODES.map((m) => m.value)).toEqual(["peak", "rms", "lufs"]);
  });

  it("splits only inside the clip", () => {
    const clip = { id: 4, start: 8, length: 4 };
    expect(g.splitCommand(clip, 10)).toEqual({ type: "split_clip", clip: 4, at: 10 });
    expect(g.splitCommand(clip, 8)).toBeNull();
    expect(g.splitCommand(clip, 12)).toBeNull();
    expect(g.splitCommand(clip, 3)).toBeNull();
  });
});
