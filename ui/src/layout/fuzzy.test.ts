import { describe, expect, it } from "vitest";
import { fuzzyFilter, fuzzyScore } from "./fuzzy";

describe("fuzzy", () => {
  it("matches subsequences and rejects the rest", () => {
    expect(fuzzyScore("pr", "Piano roll")).toBeGreaterThan(0);
    expect(fuzzyScore("xyz", "Piano roll")).toBe(-1);
    expect(fuzzyScore("", "anything")).toBe(0);
  });
  it("ranks word starts and runs first", () => {
    const items = ["Show mixer", "Remix track", "Mute selected track"];
    expect(fuzzyFilter(items, "mix", (s) => s)[0]).toBe("Show mixer");
    expect(fuzzyFilter(items, "mst", (s) => s)[0]).toBe("Mute selected track");
  });
});
