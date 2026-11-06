import { describe, expect, it } from "vitest";
import { replaces, saveTarget } from "./saveTarget";

const recent = [
  { path: "/data/projects/Song A.nervess", name: "Song A", at: 1 },
  { path: "/data/projects/v1.2", name: "Odd", at: 2 },
];

describe("saveTarget", () => {
  it("resolves names the way the studio does", () => {
    expect(saveTarget("/data/projects", "Song A")).toBe("/data/projects/Song A.nervess");
    expect(saveTarget("/data/projects/", "  Song A.nervess ")).toBe("/data/projects/Song A.nervess");
    expect(saveTarget("/data/projects", "/elsewhere/x")).toBe("/elsewhere/x.nervess");
    expect(saveTarget("/data/projects", "v1.2")).toBe("/data/projects/v1.2");
    expect(saveTarget("C:\\Users\\me\\projects", "Beat")).toBe("C:\\Users\\me\\projects\\Beat.nervess");
  });
  it("finds the recent project a save would replace, but not the open one's own file", () => {
    expect(replaces(recent, "/data/projects", "Song A", null)?.name).toBe("Song A");
    expect(replaces(recent, "/data/projects", "Song A", "/data/projects/Song A.nervess")).toBeNull();
    expect(replaces(recent, "/data/projects", "Song B", null)).toBeNull();
  });
});
