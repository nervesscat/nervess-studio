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
  });
  it("says what it did", () => {
    expect(replyNotice("slice_clip", { count: 1 })).toBe("Sliced into 1 piece");
    expect(replyNotice("slice_to_sampler", { slices: [{}, {}] })).toBe("2 slices mapped to a sampler");
    expect(replyNotice("detect_transients", {})).toBeNull();
  });
});
