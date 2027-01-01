import { describe, expect, it } from "vitest";
import { KEPT, readKept } from "./prefs";

describe("the piano roll's kept settings", () => {
  it("come back as they were, and a damaged one as its default", () => {
    expect(readKept(JSON.stringify({ scale: "Minor", root: 9, snap: "x", follow: false }))).toEqual({ ...KEPT, scale: "Minor", root: 9, follow: false });
    expect(readKept("not json")).toEqual(KEPT);
    expect(readKept(null)).toEqual(KEPT);
  });
  it("leave another song's track out of the ghosts", () => {
    expect(readKept(JSON.stringify({ ghostSource: "12" })).ghostSource).toBe("track");
    expect(readKept(JSON.stringify({ ghostSource: "all" })).ghostSource).toBe("all");
  });
});
