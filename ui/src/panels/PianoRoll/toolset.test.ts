import { describe, expect, it } from "vitest";
import { rollHint, TOOLS } from "./toolset";

describe("what the status bar says over the piano roll", () => {
  it("differs by place, by tool, and over a note", () => {
    expect(rollHint("grid", "draw", false)).toContain("Click: add");
    expect(rollHint("grid", "draw", true)).toContain("Right-click: delete");
    // A tool that acts on notes does so over a note too.
    expect(rollHint("grid", "slice", true)).toBe(rollHint("grid", "slice", false));
    expect(rollHint("velocity", "draw", false)).toContain("velocity");
    expect(new Set(TOOLS.map((t) => rollHint("grid", t.tool, false))).size).toBe(TOOLS.length);
  });
});
