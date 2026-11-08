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
  it("puts the query as one unbroken piece before a scattered match", () => {
    const items = ["Tempo +0.1 BPM", "Tempo +1 BPM"];
    expect(fuzzyFilter(items, "Tempo +1", (s) => s)[0]).toBe("Tempo +1 BPM");
    expect(fuzzyFilter(items, "tempo +0.1", (s) => s)[0]).toBe("Tempo +0.1 BPM");
    expect(fuzzyFilter(["Undo history", "Undo"], "undo", (s) => s)[0]).toBe("Undo");
  });
});
