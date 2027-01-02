import { describe, expect, it } from "vitest";
import { fuzzyFilter, fuzzyScore, saysIt } from "./fuzzy";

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
  it("leaves out texts that only hold the letters, unless nothing better is there", () => {
    const items = ["Add effect: Tape Echo — Dub Echo", "Add effect: Delay", "Add effect: Beat Repeat — Echo Fade"];
    expect(fuzzyFilter(items, "fade", (s) => s)).toEqual(["Add effect: Beat Repeat — Echo Fade"]);
    expect(fuzzyFilter(items, "add del", (s) => s)).toEqual(["Add effect: Delay"]);
    expect(fuzzyFilter(items, "dly", (s) => s)).toEqual(["Add effect: Delay"]);
    // A word does not run over into the next one: "guitAR Plate" is no arp.
    expect(fuzzyFilter(["Plate Reverb — Guitar Plate", "Pro-One — Arp Pulse"], "arp", (s) => s)).toEqual(["Pro-One — Arp Pulse"]);
    expect(saysIt("pr", "Piano roll")).toBe(true);
    expect(saysIt("mix", "Remix track")).toBe(true);
    expect(saysIt("mst", "Mute selected track")).toBe(true);
  });
});
