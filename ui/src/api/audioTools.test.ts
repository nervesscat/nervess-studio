import { afterEach, describe, expect, it, vi } from "vitest";
import { audioTool, madeClips, replyNotice } from "./audioTools";

const reply = (status: number, body: unknown) => new Response(JSON.stringify(body), { status });

afterEach(() => vi.unstubAllGlobals());

describe("audioTool", () => {
  it("posts the arguments to the tool's route and answers its reply", async () => {
    const fetch = vi.fn(async () => reply(200, { pieces: [7, 8], count: 2, revision: 3 }));
    vi.stubGlobal("fetch", fetch);
    const r = await audioTool("slice_clip", { clip: 5, sensitivity: 0.7 });
    expect(r.pieces).toEqual([7, 8]);
    const [url, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/audio-tools/slice_clip");
    expect(init.method).toBe("POST");
    expect(JSON.parse(init.body as string)).toEqual({ clip: 5, sensitivity: 0.7 });
  });
  it("levels a clip through its route", async () => {
    const body = { clip: 5, points: 3, level_db_before: [-30, -12], level_db_after: [-21, -19] };
    const fetch = vi.fn(async () => reply(200, body));
    vi.stubGlobal("fetch", fetch);
    const r = await audioTool("level_clip", { clip: 5, target_db: -18 });
    expect(r.level_db_after).toEqual([-21, -19]);
    const [url, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/audio-tools/level_clip");
    expect(JSON.parse(init.body as string)).toEqual({ clip: 5, target_db: -18 });
  });
  it("throws the tool's error", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => reply(422, { error: "clip 5 is not an audio clip" })));
    await expect(audioTool("detect_transients", { clip: 5 })).rejects.toThrow("clip 5 is not an audio clip");
  });
});

describe("replies", () => {
  it("names the clips a tool made", () => {
    expect(madeClips("slice_clip", { pieces: [3, 4] })).toEqual([3, 4]);
    expect(madeClips("consolidate_clips", { clip: 9, file: "a.wav" })).toEqual([9]);
    expect(madeClips("detect_transients", { clip: 9, transients: [] })).toEqual([]);
    expect(madeClips("bounce_selection", null)).toEqual([]);
    expect(madeClips("strip_silence", { clips: [5, 6, 7], removed: 2 })).toEqual([5, 6, 7]);
    expect(madeClips("fade_clips", { clips: [5] })).toEqual([]);
    expect(madeClips("level_clip", { clip: 5, points: 14 })).toEqual([]);
    expect(madeClips("crossfade_clips", { left: 1, right: 2, from: 3.875, to: 4.125, overlap: 0.25 })).toEqual([]);
  });
  it("says what it did", () => {
    expect(replyNotice("slice_clip", { count: 1 })).toBe("Sliced into 1 piece");
    expect(replyNotice("slice_to_sampler", { slices: [{}, {}] })).toBe("2 slices mapped to a sampler");
    expect(replyNotice("detect_transients", {})).toBeNull();
    expect(replyNotice("strip_silence", { clips: [1, 2, 3], removed: 2 })).toBe("Kept 3 parts, removed 2");
    expect(replyNotice("strip_silence", { clips: [1], removed: 0 })).toBe("No silence long enough to strip");
    expect(replyNotice("fade_clips", { clips: [1, 2] })).toBe("Fades set on 2 clips");
    expect(replyNotice("crossfade_clips", { overlap: 0.25 })).toBe("Crossfade of 0.25 beats");
    expect(replyNotice("crossfade_clips", { overlap: 1 })).toBe("Crossfade of 1 beat");
    expect(replyNotice("level_clip", { clip: 5, points: 14, level_db_before: [-31.2, -10.6], level_db_after: [-21.4, -19.1] })).toBe(
      "Levelled: 14 points, -31..-11 dB → -21..-19 dB",
    );
    expect(replyNotice("level_clip", { clip: 5, points: 1, level_db_before: [-30, -30], level_db_after: [-20, -20] })).toBe(
      "Levelled: 1 point, -30..-30 dB → -20..-20 dB",
    );
    expect(replyNotice("level_clip", { clip: 5, points: 0 })).toBe("Nothing loud enough to level");
  });
});

describe("warp tools", () => {
  it("make no clips and say what they did", () => {
    expect(madeClips("warp_clip", { clip: 3, warp: true })).toEqual([]);
    expect(madeClips("quantize_audio", { clip: 3, transients: [] })).toEqual([]);
    expect(replyNotice("warp_clip", { clip: 3, detected_bpm: 95.8 })).toBe("Original tempo: 95.8 bpm (detected)");
    expect(replyNotice("warp_clip", { clip: 3, original_bpm: 96 })).toBeNull();
    expect(replyNotice("quantize_audio", { clip: 3, transients: [{}, {}, {}] })).toBe("3 hits on the grid");
  });
});
