import { describe, expect, it } from "vitest";
import { clock, describeSummary } from "./versions";

describe("versions", () => {
  it("formats durations as a clock", () => {
    expect(clock(0)).toBe("0:00");
    expect(clock(205)).toBe("3:25");
    expect(clock(3725)).toBe("1:02:05");
  });

  it("describes a project in one line", () => {
    const s = {
      name: "Song",
      tempo_bpm: 128,
      time_signature: [4, 4] as [number, number],
      tracks: 1,
      clips: 24,
      length_beats: 64,
      duration_secs: 30,
      thumbnail: [],
    };
    expect(describeSummary(s)).toBe("128 bpm · 4/4 · 0:30 · 1 track, 24 clips");
    expect(describeSummary({ ...s, tempo_bpm: 97.5 })).toContain("97.5 bpm");
  });
});
