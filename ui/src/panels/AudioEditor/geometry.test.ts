import { describe, expect, it } from "vitest";
import type { Clip, Warp } from "../../api/types";
import { PLAIN_WARP } from "../../lib/warp";
import { beatOf, clipTimeMap, columns, fitLength, fitView, gridBeats, hitMarker, isAudio, scaledBpm, xOf, zoomAt, type View } from "./geometry";

const view: View = { beatPx: 100, scrollBeat: 0, width: 400, height: 100 };

const clip = (warp?: Partial<Warp>, offset = 0): Clip => ({
  id: 7,
  track: 1,
  name: "Loop",
  start: 4,
  length: 4,
  content: {
    type: "audio",
    source: "loop.wav",
    offset_seconds: offset,
    gain_db: 0,
    fade_in_beats: 0,
    fade_out_beats: 0,
    warp: warp ? { ...PLAIN_WARP, ...warp } : undefined,
  },
});

describe("audio editor geometry", () => {
  it("maps beats and pixels both ways and zooms around the pointer", () => {
    expect(xOf(view, 1.5)).toBe(150);
    expect(beatOf(view, 150)).toBe(1.5);
    const z = zoomAt(view, 200, 2);
    expect(z.beatPx).toBe(200);
    expect(beatOf(z, 200)).toBeCloseTo(2);
    const f = fitView(424, 100, 4);
    expect(f.beatPx).toBe(100);
  });

  it("maps unwarped clips at the project tempo and warped ones through their markers", () => {
    const c = clip(undefined, 1);
    if (!isAudio(c)) throw new Error();
    expect(clipTimeMap(c, 120).secondsAt(2)).toBeCloseTo(2);
    const w = clip({ enabled: true, original_bpm: 60, markers: [{ id: 1, sample_seconds: 0, beat: 0 }, { id: 2, sample_seconds: 1, beat: 4 }] });
    if (!isAudio(w)) throw new Error();
    expect(clipTimeMap(w, 120).secondsAt(2)).toBeCloseTo(0.5);
  });

  it("finds the marker under the pointer", () => {
    const ms = [{ id: 1, sample_seconds: 0, beat: 1 }, { id: 2, sample_seconds: 1, beat: 1.06 }];
    expect(hitMarker(view, ms, 103)?.id).toBe(1);
    expect(hitMarker(view, ms, 105)?.id).toBe(2);
    expect(hitMarker(view, ms, 130)).toBeNull();
  });

  it("draws the stretched sample stretched", () => {
    // 1 bucket per 0.1 s; loud only in the second half-second of the sample.
    const min = Array.from({ length: 10 }, (_, i) => (i >= 5 ? -0.5 : 0));
    const max = min.map((v) => Math.abs(v));
    const peaks = { sample_rate: 10, frames_per_bucket: 1, min, max };
    const w = clip({ enabled: true, original_bpm: 120 });
    if (!isAudio(w)) throw new Error();
    // 120 bpm: beat 1 is sample second 0.5, so columns from x = 100 on are loud.
    const cols = columns(view, clipTimeMap(w, 120), peaks, 1, 10);
    expect(cols.find((c) => c.x === 50)?.hi).toBe(0);
    expect(cols.find((c) => c.x === 120)?.hi).toBe(0.5);
    // Past the sample's end (2 beats = 1 s), nothing is drawn.
    expect(cols.some((c) => c.x >= 210)).toBe(false);
  });

  it("lays the grid on the arrangement's beats", () => {
    expect(gridBeats({ ...view, scrollBeat: -0.5 }, 4.25, 1)).toEqual([-0.25, 0.75, 1.75, 2.75]);
  });

  it("halves and doubles the original tempo within range", () => {
    expect(scaledBpm(87, 2)).toBe(174);
    expect(scaledBpm(87, 0.5)).toBe(43.5);
    expect(scaledBpm(600, 2)).toBe(999);
  });

  it("fits a warped clip to where its sample ends", () => {
    // 7.5 s at 96 bpm is 12 beats.
    const w = clip({ enabled: true, original_bpm: 96 });
    if (!isAudio(w)) throw new Error();
    expect(fitLength(w, 120, 7.5)).toBe(12);
    const late = clip({ enabled: true, original_bpm: 96 }, 9);
    if (!isAudio(late)) throw new Error();
    expect(fitLength(late, 120, 7.5)).toBeNull();
  });
});
