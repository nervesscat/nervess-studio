import { describe, expect, it } from "vitest";
import type { Clip, Warp, WarpMarker } from "../../api/types";
import { PLAIN_WARP } from "../../lib/warp";
import { PAD, type View } from "./geometry";
import { addCommands, bpmInName, dragMarkers, fitLength, hitMarker, moveCommand, playsToEnd, scaledBpm, warpedSecondsAt } from "./warp";

const view: View = { pxPerBeat: 100, scrollBeat: 0, width: 800, height: 120 };
const mk = (id: number, sample_seconds: number, beat: number): WarpMarker => ({ id, sample_seconds, beat });

function clip(warp?: Partial<Warp>, extra: Partial<Extract<Clip["content"], { type: "audio" }>> = {}): Clip {
  return {
    id: 7,
    track: 1,
    name: "Loop",
    start: 4,
    length: 4,
    content: {
      type: "audio",
      source: "loop.wav",
      offset_seconds: 0,
      gain_db: 0,
      fade_in_beats: 0,
      fade_out_beats: 0,
      warp: warp ? { ...PLAIN_WARP, ...warp } : undefined,
      ...extra,
    },
  };
}

describe("audio clip warp", () => {
  it("reads the tempo a file name states", () => {
    expect(bpmInName("/data/samples/101 Bassline 120 BPM Em-85ba00eea5af0028.flac")).toBe(120);
    expect(bpmInName("loop_90bpm.wav")).toBe(90);
    expect(bpmInName("/120 bpm/Kick 12.wav")).toBeUndefined();
    expect(bpmInName("Bpm test 9 bpm.wav")).toBeUndefined();
  });

  it("knows a clip that plays its whole sample", () => {
    // 4 s of sample from the start, over 8 beats: at 120 to its end, at 128 not.
    const c = { ...clip(), length: 8 };
    expect(playsToEnd(c, 0, 120, 4)).toBe(true);
    expect(playsToEnd(c, 0, 128, 4)).toBe(false);
  });

  it("draws a warped clip's pixels through its warp, and leaves others alone", () => {
    expect(warpedSecondsAt(clip(), 120, 100)).toBeUndefined();
    // 60 bpm sample in a clip: one beat is one second of it.
    const at = warpedSecondsAt(clip({ enabled: true, original_bpm: 60 }), 120, 100)!;
    expect(at(150)).toBeCloseTo(1.5);
    const marked = clip({ enabled: true, original_bpm: 60, markers: [mk(1, 0, 0), mk(2, 1, 2)] });
    expect(warpedSecondsAt(marked, 120, 100)!(100)).toBeCloseTo(0.5);
  });

  it("finds the marker under the pointer", () => {
    const ms = [mk(1, 0, 1), mk(2, 1, 1.06)];
    expect(hitMarker(ms, PAD + 103, view)?.id).toBe(1);
    expect(hitMarker(ms, PAD + 105, view)?.id).toBe(2);
    expect(hitMarker(ms, PAD + 140, view)).toBeNull();
  });

  it("drags a marker's beat onto the grid, or slides the sound under it", () => {
    const c = clip({ enabled: true, original_bpm: 120, markers: [mk(1, 0, 0), mk(2, 1, 2), mk(3, 2, 4)] });
    const ms = (c.content.type === "audio" && c.content.warp?.markers) || [];
    // To x = beat 2.62: snapped to the beat grid of the arrangement (clip at 4) is 3.
    const moved = dragMarkers(c, 120, ms, 2, PAD + 200, PAD + 262, view, 1, { slip: false, free: false });
    expect(moved[1].beat).toBe(3);
    const free = dragMarkers(c, 120, ms, 2, PAD + 200, PAD + 262, view, 1, { slip: false, free: true });
    expect(free[1].beat).toBeCloseTo(2.62);
    // Slip half a beat later: between markers 1 and 2 that is a quarter second of sample.
    const slid = dragMarkers(c, 120, ms, 2, PAD + 100, PAD + 150, view, 1, { slip: true, free: false });
    expect(slid[1].sample_seconds).toBeCloseTo(1.25);
    expect(slid[1].beat).toBe(2);
    expect(moveCommand(c, ms[1], slid[1], true)).toEqual({ type: "move_warp_marker", clip: 7, marker: 2, beat: 2, sample_seconds: 1.25 });
    expect(moveCommand(c, ms[1], moved[1], false).sample_seconds).toBeNull();
  });

  it("adds a marker on the sound under the pointer, turning warp on with it", () => {
    const cmds = addCommands(clip(), 120, PAD + 200, view)!;
    expect(cmds[0]).toEqual({ type: "set_audio_warp", clip: 7, enabled: true });
    // Unwarped at 120 bpm: beat 2 plays second 1.
    expect(cmds[1]).toMatchObject({ type: "add_warp_marker", sample_seconds: 1, beat: 2 });
    expect(addCommands(clip({ enabled: true, original_bpm: 120 }), 120, PAD + 200, view)).toHaveLength(1);
    expect(addCommands(clip(), 120, PAD + 900, view)).toBeNull();
  });

  it("halves, doubles and fits", () => {
    expect(scaledBpm(87, 2)).toBe(174);
    expect(scaledBpm(87, 0.5)).toBe(43.5);
    expect(scaledBpm(600, 2)).toBe(999);
    // 7.5 s at 96 bpm is 12 beats; unwarped there is nothing to fit.
    expect(fitLength(clip({ enabled: true, original_bpm: 96 }), 120, 7.5)).toBe(12);
    expect(fitLength(clip(), 120, 7.5)).toBeNull();
  });
});
