import { describe, expect, it } from "vitest";
import type { SampleEntry } from "../../api/types";
import { filterSamples, formatSeconds } from "./samples";

const s = (name: string): SampleEntry => ({ name, path: `/d/${name}.wav`, seconds: 1, sample_rate: 44100, channels: 1, bits_per_sample: 16 });

describe("browser samples", () => {
  it("filters by every word of the query", () => {
    const list = [s("Kick 909"), s("Snare 909"), s("Kick 808")];
    expect(filterSamples(list, "kick").map((x) => x.name)).toEqual(["Kick 909", "Kick 808"]);
    expect(filterSamples(list, "909 kick").map((x) => x.name)).toEqual(["Kick 909"]);
    expect(filterSamples(list, "").length).toBe(3);
  });

  it("formats lengths compactly", () => {
    expect(formatSeconds(0.25)).toBe("0.3s");
    expect(formatSeconds(75.04)).toBe("1:15.0");
  });
});
