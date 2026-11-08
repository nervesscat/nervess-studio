import { describe, expect, it } from "vitest";
import type { UnsavedItem } from "../../api/types";
import { contents, fromMinutes, newerBy, shouldAskToRecover, toMinutes } from "./unsaved";

const item = (o: Partial<UnsavedItem> = {}): UnsavedItem => ({
  autosave: "/data/autosave/Song.nervess",
  source: "/songs/Song.nervess",
  name: "Song",
  at: 10_000,
  saved_at: 9_700,
  tracks: 1,
  clips: 3,
  ...o,
});

describe("unsaved work", () => {
  it("asks only after a crash that left work behind", () => {
    const crashed = { pid: 1, started: 0 };
    expect(shouldAskToRecover(null)).toBe(false);
    expect(shouldAskToRecover({ crashed: null, items: [item()] })).toBe(false);
    expect(shouldAskToRecover({ crashed, items: [] })).toBe(false);
    expect(shouldAskToRecover({ crashed, items: [item()] })).toBe(true);
  });

  it("says what an autosave holds and how much newer it is", () => {
    expect(contents(item())).toBe("1 track, 3 clips");
    expect(newerBy(item())).toBe("5 min newer than the file");
    expect(newerBy(item({ saved_at: 9_990 }))).toBe("10 s newer than the file");
    expect(newerBy(item({ source: null, saved_at: null }))).toBe("never saved");
    expect(newerBy(item({ saved_at: null }))).toBe("its file is missing");
  });

  it("converts the interval between minutes and seconds", () => {
    expect(toMinutes(120)).toBe(2);
    expect(fromMinutes(2.5)).toBe(150);
    expect(fromMinutes(0)).toBe(1);
  });
});
