import { describe, expect, it } from "vitest";
import type { BrowserEntry } from "../../api/types";
import { searchParams } from "../../api/browser";
import { fmtSeconds, listStep, splitTags, tempoRange, keyShift, parseKey, previewPlan, queryFor, refine, secondsToNextBar, subfolders } from "./model";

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

  it("moves the list cursor with the arrows, Home, End and the page keys, within the list", () => {
    expect(listStep("ArrowDown", -1, 5)).toBe(0);
    expect(listStep("ArrowDown", 4, 5)).toBe(4);
    expect(listStep("ArrowUp", 0, 5)).toBe(0);
    expect(listStep("Home", 3, 5)).toBe(0);
    expect(listStep("End", 1, 5)).toBe(4);
    expect(listStep("PageDown", 2, 30, 10)).toBe(12);
    expect(listStep("PageDown", 25, 30, 10)).toBe(29);
    expect(listStep("PageDown", -1, 30, 10)).toBe(10);
    expect(listStep("PageUp", 4, 30, 10)).toBe(0);
    expect(listStep("PageUp", 15, 30, 10)).toBe(5);
    expect(listStep("Enter", 2, 5)).toBeNull();
    expect(listStep("End", 0, 0)).toBeNull();
  });
});

describe("a list with an order of its own", () => {
  const e = (name: string, x: Partial<BrowserEntry> = {}) => ({ name, rel: `Drums/${name}.flac`, path: name, place: "Library", tags: ["drums"], category: "Drums", loop: false, seconds: 1, ...x }) as BrowserEntry;
  const list = [e("Snare", { seconds: 3 }), e("Cowbell", { seconds: 2, tags: ["Perc"] }), e("Bass loop", { seconds: 1, loop: true, bpm: 120, key: "Em" })];
  const names = (q: Parameters<typeof refine>[1], sort: Parameters<typeof refine>[2] = null) => refine(list, q, sort).map((x) => x.name);
  it("keeps its order, and is searched, filtered and sorted as the library is", () => {
    expect(names({})).toEqual(["Snare", "Cowbell", "Bass loop"]);
    expect(names({ text: "cow DRUMS" })).toEqual(["Cowbell"]);
    expect(names({ tags: ["perc"] })).toEqual(["Cowbell"]);
    expect(names({ loops: true })).toEqual(["Bass loop"]);
    expect(names({ key: "Em" })).toEqual(["Bass loop"]);
    expect(names({ key: "E" })).toEqual([]);
    expect(names({ bpm_min: 110, bpm_max: 130 })).toEqual(["Bass loop"]);
    expect(names({}, "seconds")).toEqual(["Bass loop", "Cowbell", "Snare"]);
    expect(names({}, "name")).toEqual(["Bass loop", "Cowbell", "Snare"]);
  });
});
