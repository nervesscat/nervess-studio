import { expect, it, vi } from "vitest";
import { api } from "../api/client";
import type { SamplePeaks } from "../api/types";
import { clearPeaks, missingFile, peaksFor, retryPeaks } from "./peaks";

it("asks again for a file that could not be read once it may be back", async () => {
  const peaks = { per_second: 100 } as unknown as SamplePeaks;
  const ask = vi.spyOn(api, "samplePeaks").mockRejectedValueOnce(new Error("gone")).mockResolvedValue(peaks);
  clearPeaks();
  peaksFor("a/vocal.wav", 100, [100]);
  await new Promise((r) => setTimeout(r));
  expect(peaksFor("a/vocal.wav", 100, [100])).toBe("failed");
  retryPeaks();
  peaksFor("a/vocal.wav", 100, [100]);
  await new Promise((r) => setTimeout(r));
  expect(peaksFor("a/vocal.wav", 100, [100])).toBe(peaks);
  expect(ask).toHaveBeenCalledTimes(2);
});

it("names the missing file without its folder", () => {
  expect(missingFile("samples/vocal take 3.wav")).toBe("File missing: vocal take 3.wav");
  expect(missingFile("C:\\music\\kick.wav")).toBe("File missing: kick.wav");
});
