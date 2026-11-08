import { describe, expect, it } from "vitest";
import type { Track } from "../../api/types";
import { memberCount, visibleStrips } from "./fold";

const t = (id: number, kind: string, group?: number) => ({ id, name: `T${id}`, kind, group }) as unknown as Track;

describe("mixer group folding", () => {
  const tracks = [t(1, "group"), t(2, "group", 1), t(3, "instrument", 2), t(4, "instrument", 1), t(5, "audio")];
  it("hides everything inside a folded group, nested too, and keeps the group", () => {
    expect(visibleStrips(tracks, [1]).map((x) => x.id)).toEqual([1, 5]);
    expect(visibleStrips(tracks, [2]).map((x) => x.id)).toEqual([1, 2, 4, 5]);
    expect(visibleStrips(tracks, []).map((x) => x.id)).toEqual([1, 2, 3, 4, 5]);
  });
  it("ignores a folded id that is not a group", () => {
    expect(visibleStrips(tracks, [5]).length).toBe(5);
  });
  it("counts a group's own tracks", () => {
    expect(memberCount(tracks, 1)).toBe(2);
  });
});
