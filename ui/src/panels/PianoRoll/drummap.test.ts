import { describe, expect, it } from "vitest";
import { DRUM_KIT, drumLabel, drumName, GM_FIRST, GM_LAST, isDrumKind } from "./drummap";

describe("GM drum map", () => {
  it("names keys 35..81", () => {
    expect([GM_FIRST, GM_LAST]).toEqual([35, 81]);
    expect(drumName(35)).toBe("Acoustic Bass Drum");
    expect(drumName(36)).toBe("Bass Drum 1");
    expect(drumName(38)).toBe("Acoustic Snare");
    expect(drumName(42)).toBe("Closed Hi-Hat");
    expect(drumName(46)).toBe("Open Hi-Hat");
    expect(drumName(56)).toBe("Cowbell");
    expect(drumName(81)).toBe("Open Triangle");
    expect(drumName(34)).toBeNull();
    expect(drumName(82)).toBeNull();
  });

  it("has a short label for every key and the kit's rows are named", () => {
    for (let p = 35; p <= 81; p++) expect(drumLabel(p)!.length).toBeLessThanOrEqual(9);
    for (const p of DRUM_KIT) expect(drumName(p)).not.toBeNull();
  });

  it("spots drum instruments", () => {
    expect(isDrumKind("synth.drums")).toBe(true);
    expect(isDrumKind("synth.drumkit")).toBe(true);
    expect(isDrumKind("synth.fm4")).toBe(false);
    expect(isDrumKind(null)).toBe(false);
  });
});
