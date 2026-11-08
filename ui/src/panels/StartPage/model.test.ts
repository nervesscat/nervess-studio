import { describe, expect, it } from "vitest";
import type { Project, Template } from "../../api/types";
import { ago, byGenre, isBlank } from "./model";

const tpl = (name: string, genre: string, builtin = true): Template => ({
  name,
  genre,
  description: "",
  tags: [],
  builtin,
  created: 0,
  modified: 0,
});

describe("start page", () => {
  it("groups templates by genre, the user's own last", () => {
    const g = byGenre([tpl("House", "House"), tpl("Deep", "House"), tpl("Boom Bap", "Hip Hop"), tpl("Mine", "", false)]);
    expect(g.map(([k, v]) => [k, v.length])).toEqual([
      ["House", 2],
      ["Hip Hop", 1],
      ["Yours", 1],
    ]);
  });

  it("knows an untouched project", () => {
    const p = { tracks: [], clips: [], file: { path: null, dirty: false } } as unknown as Project;
    expect(isBlank(null)).toBe(false);
    expect(isBlank(p)).toBe(true);
    expect(isBlank({ ...p, file: { path: "/a.nervess", dirty: false } } as Project)).toBe(false);
    expect(isBlank({ ...p, tracks: [{}] } as unknown as Project)).toBe(false);
  });

  it("says when, relative to today", () => {
    const now = 20 * 86400 + 3600;
    expect(ago(now - 60, now)).toMatch(/^Today/);
    expect(ago(now - 86400, now)).toBe("Yesterday");
    expect(ago(now - 3 * 86400, now)).toBe("3 days ago");
  });
});
