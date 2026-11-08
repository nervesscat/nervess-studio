import { describe, expect, it } from "vitest";
import { searchParams } from "../../api/browser";
import { fmtSeconds, splitTags, tempoRange, keyShift, parseKey, previewPlan, queryFor, secondsToNextBar, subfolders } from "./model";

describe("sample browser model", () => {
  it("reads keys and finds the shortest shift between them", () => {
    expect(parseKey("Am")).toEqual({ pc: 9, minor: true });
    expect(parseKey("F# minor")).toEqual({ pc: 6, minor: true });
    expect(parseKey("Eb")).toEqual({ pc: 3, minor: false });
    expect(parseKey("H")).toBeNull();
    expect(keyShift("C", "D")).toBe(2);
    expect(keyShift("C", "A")).toBe(-3);
    expect(keyShift("Am", "C")).toBe(0);
    expect(keyShift("Am", "Bm")).toBe(2);
    expect(keyShift(undefined, "C")).toBeNull();
  });

  it("stretches synced loops to the project tempo, at half or double time when closer", () => {
    const loop = { bpm: 120, loop: true, key: "Am" };
    expect(previewPlan(loop, 126, { tempo: true, key: false })).toMatchObject({ rate: 1.05, preservePitch: true, loop: true });
    expect(previewPlan({ ...loop, bpm: 70 }, 140, { tempo: true, key: false }).rate).toBe(1);
    expect(previewPlan({ ...loop, bpm: 85 }, 174, { tempo: true, key: false }).rate).toBeCloseTo(174 / 170);
    expect(previewPlan(loop, 126, { tempo: false, key: false }).rate).toBe(1);
  });

  it("repitches keyed one-shots to the project key", () => {
    const shot = { key: "C", loop: false };
    const p = previewPlan(shot, 120, { tempo: true, key: true, projectKey: "D" });
    expect(p.rate).toBeCloseTo(Math.pow(2, 2 / 12));
    expect(p.preservePitch).toBe(false);
    expect(p.label).toContain("+2");
    expect(previewPlan(shot, 120, { tempo: true, key: true, projectKey: "C" }).rate).toBe(1);
  });

  it("builds queries for views and the URL for them", () => {
    const q = queryFor({ kind: "place", place: "Library", folder: "Drums" }, "kick", { tags: ["808"], loops: false });
    expect(q).toMatchObject({ place: "Library", folder: "Drums", text: "kick", tags: ["808"], loops: false });
    expect(queryFor({ kind: "favourites" }, "", { tags: [] }).favourites).toBe(true);
    const p = searchParams(q);
    expect(p.get("tags")).toBe("808");
    expect(p.get("loops")).toBeNull();
    expect(p.get("folder")).toBe("Drums");
  });

  it("lists subfolders, formats lengths and finds the next bar", () => {
    const es = [{ rel: "Drums/909/01 Kick.flac" }, { rel: "Drums/808/01 Kick.flac" }, { rel: "Loops/a.flac" }, { rel: "top.wav" }];
    expect(subfolders(es)).toEqual(["Drums", "Loops"]);
    expect(subfolders(es, "Drums")).toEqual(["Drums/808", "Drums/909"]);
    expect(fmtSeconds(0.42)).toBe("0.42s");
    expect(fmtSeconds(65)).toBe("1:05");
    expect(secondsToNextBar(3, 120, 4)).toBeCloseTo(0.5);
    expect(secondsToNextBar(4, 120, 4)).toBe(0);
    expect(tempoRange(125)).toEqual([117.5, 132.5]);
    expect(splitTags("Verse, keeper,, too bright , verse")).toEqual(["verse", "keeper", "too bright"]);
  });
});
