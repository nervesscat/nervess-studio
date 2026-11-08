import { describe, expect, it } from "vitest";
import { SCALES } from "./geometry";
import { GENERATORS, keyName, TRANSFORMS, transformArgs } from "./transforms";

describe("transform menu", () => {
  it("names the key as the music tools read it", () => {
    expect(keyName(0, "Chromatic")).toBe("C major");
    expect(keyName(1, "Dorian")).toBe("C# dorian");
    expect(keyName(9, "Harmonic minor")).toBe("A harmonic minor");
    // Every scale the roll offers is one the tools know (spaces read as underscores there).
    const known = ["major", "minor", "dorian", "phrygian", "lydian", "mixolydian", "harmonic minor", "melodic minor", "major pentatonic", "minor pentatonic", "blues"];
    for (const s of Object.keys(SCALES).filter((s) => s !== "Chromatic")) expect(known).toContain(s.toLowerCase());
  });

  it("offers writers with a progression or a genre each", () => {
    const all = GENERATORS.flatMap((g) => g.items);
    expect(all.every((t) => t.tool.startsWith("write_"))).toBe(true);
    expect(all.find((t) => t.label === "Hip-hop")!.args).toEqual({ genre: "hiphop" });
    expect(transformArgs(all[0], 3, 9, "Minor")).toEqual({ progression: "pop", clip: 3, key: "A minor" });
  });

  it("gives every entry the clip and the key", () => {
    const all = TRANSFORMS.flatMap((g) => g.items);
    expect(new Set(all.map((t) => t.label)).size).toBe(all.length);
    const t = all.find((t) => t.label === "Drop 2")!;
    expect(transformArgs(t, 7, 2, "Minor")).toEqual({ voicing: "drop2", clip: 7, key: "D minor" });
  });
});
