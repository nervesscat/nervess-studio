import { describe, expect, it } from "vitest";
import type { Track } from "../../api/types";
import { ALL_VIEW, hiddenCount, loadView, saveView, VIEW_KEY, viewTracks } from "./views";

const t = (id: number, kind: Track["kind"]) => ({ id, kind }) as Track;
const mem = () => {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
};

describe("mixer views", () => {
  it("filters strips by kind and counts what is hidden", () => {
    const tracks = [t(1, "instrument"), t(2, "audio"), t(3, "group"), t(4, "return")];
    expect(viewTracks(tracks, ALL_VIEW)).toHaveLength(4);
    expect(viewTracks(tracks, { ...ALL_VIEW, tracks: false }).map((x) => x.id)).toEqual([3, 4]);
    expect(hiddenCount(tracks, 2, { ...ALL_VIEW, returns: false, vcas: false })).toBe(3);
  });

  it("remembers the view and reads junk as everything shown", () => {
    const s = mem();
    expect(loadView(s)).toEqual(ALL_VIEW);
    saveView({ ...ALL_VIEW, groups: false }, s);
    expect(loadView(s).groups).toBe(false);
    s.setItem(VIEW_KEY, "{oops");
    expect(loadView(s)).toEqual(ALL_VIEW);
  });
});
