import { describe, expect, it } from "vitest";
import { useStudio } from "./store";

describe("store", () => {
  it("keeps the selection", () => {
    useStudio.getState().select({ selectedTrack: 3 });
    expect(useStudio.getState().selectedTrack).toBe(3);
  });
});
