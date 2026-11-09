import { describe, expect, it } from "vitest";
import { nextArea } from "./focus";

describe("panel focus cycling", () => {
  const shown = ["browser", "playlist", "mixer", "log"];
  it("steps in reading order and wraps", () => {
    expect(nextArea(shown, "browser", 1)).toBe("playlist");
    expect(nextArea(shown, "playlist", 1)).toBe("mixer");
    expect(nextArea(shown, "log", 1)).toBe("browser");
    expect(nextArea(shown, "browser", -1)).toBe("log");
  });
  it("starts at an end when focus is in no panel", () => {
    expect(nextArea(shown, null, 1)).toBe("browser");
    expect(nextArea(shown, "transport", -1)).toBe("log");
  });
  it("skips panels not on screen", () => {
    expect(nextArea(["playlist"], "playlist", 1)).toBe("playlist");
    expect(nextArea([], null, 1)).toBeNull();
  });
});
