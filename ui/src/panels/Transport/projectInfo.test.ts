import { describe, expect, it } from "vitest";
import { EMPTY_INFO, infoCommand, parseTags } from "./projectInfo";

describe("project info", () => {
  it("parses tags", () => {
    expect(parseTags("lofi, rain , ,Chill, LOFI")).toEqual(["lofi", "rain", "Chill"]);
    expect(parseTags("")).toEqual([]);
  });

  it("sends only what changed", () => {
    expect(infoCommand(EMPTY_INFO, EMPTY_INFO)).toBeNull();
    expect(infoCommand(EMPTY_INFO, { ...EMPTY_INFO, artist: "Nerve" })).toEqual({ type: "set_project_info", artist: "Nerve" });
    const before = { ...EMPTY_INFO, tags: ["a"], notes: "x" };
    expect(infoCommand(before, { ...before, tags: ["a", "b"], notes: "x " })).toEqual({ type: "set_project_info", tags: ["a", "b"] });
  });
});
