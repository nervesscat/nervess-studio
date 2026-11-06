import { describe, expect, it } from "vitest";
import { autosavedLabel } from "./useAutosaved";

describe("autosavedLabel", () => {
  it("says how long ago", () => {
    expect(autosavedLabel(1000, 1010)).toBe("autosaved just now");
    expect(autosavedLabel(1000, 1000 + 180)).toBe("autosaved 3 min ago");
    expect(autosavedLabel(1000, 1000 + 7200)).toMatch(/^autosaved \d/);
  });
});
