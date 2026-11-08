import { describe, expect, it, vi } from "vitest";
import type { Clip } from "../../api/types";
import { duplicateLinked, linkedCopies, linkItems } from "./linkMenu";

const clip = (id: number, link?: number, type: "midi" | "audio" = "midi"): Clip => ({
  id,
  track: 1,
  name: "Riff",
  start: 4,
  length: 4,
  content: type === "midi" ? { type: "midi", notes: [] } : { type: "audio", source: "a.wav", offset_seconds: 0, gain_db: 0, fade_in_beats: 0, fade_out_beats: 0 } as Clip["content"],
  ...(link !== undefined ? { link } : {}),
});

const labels = (m: ReturnType<typeof linkItems>) => m.map((e) => (typeof e === "string" ? e : e.label));

describe("linked clips in the clip menu", () => {
  it("duplicates linked in one batch: the first copy is linked by its coming id", () => {
    expect(duplicateLinked(clip(3), 3, 4, 50)).toEqual([
      { type: "duplicate_clip", clip: 3, start: 8, track: null },
      { type: "link_clips", clips: [3, 50] },
      { type: "duplicate_clip", clip: 3, start: 12, track: null },
      { type: "duplicate_clip", clip: 3, start: 16, track: null },
    ]);
    // A linked clip's copies are linked already.
    expect(duplicateLinked(clip(3, 9), 1, 4, 50)).toEqual([{ type: "duplicate_clip", clip: 3, start: 8, track: null }]);
  });

  it("offers linking, duplicating linked and making unique where they apply", () => {
    const run = vi.fn();
    const ask = () => null;
    expect(labels(linkItems(clip(3), [clip(3)], 4, 50, run, ask))).toEqual(["Duplicate linked", "Duplicate linked N times…"]);
    expect(labels(linkItems(clip(3, 9), [clip(3, 9)], 4, 50, run, ask))).toContain("Make unique");
    const two = linkItems(clip(4), [clip(3), clip(4)], 4, 50, run, ask);
    expect(labels(two)).toEqual(["Link 2 clips"]);
    const link = two[0];
    if (typeof link !== "string") link.run!();
    expect(run).toHaveBeenCalledWith({ type: "link_clips", clips: [4, 3] });
    const mixed = linkItems(clip(3), [clip(3), clip(5, undefined, "audio")], 4, 50, run, ask)[0];
    expect(typeof mixed !== "string" && mixed.disabled).toBe(true);
  });

  it("selects every linked copy of a clip, in time order", () => {
    const a = { ...clip(3, 9), start: 8 };
    const b = { ...clip(4, 9), start: 0 };
    const all = [a, b, clip(5), clip(6, 7)];
    expect(linkedCopies(all, a)).toEqual([4, 3]);
    expect(linkedCopies(all, clip(5))).toEqual([5]);
    const select = vi.fn();
    const items = linkItems(a, [a], 4, 50, vi.fn(), () => null, select, all);
    const pick = items.find((e) => typeof e !== "string" && e.label.startsWith("Select linked copies"));
    expect(pick && typeof pick !== "string" && pick.label).toBe("Select linked copies (2)");
    if (pick && typeof pick !== "string") pick.run!();
    expect(select).toHaveBeenCalledWith([4, 3]);
  });
});
