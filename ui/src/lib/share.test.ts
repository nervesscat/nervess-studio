import { describe, expect, it } from "vitest";
import { share } from "./share";

const project = () => ({
  revision: 1,
  tracks: [
    { id: 1, name: "Drums", bus: { volume_db: 0, pan: 0 }, effects: [{ id: 5, params: { mix: 0.5 } }] },
    { id: 2, name: "Bass", bus: { volume_db: -3, pan: 0 }, effects: [] },
  ],
  clips: [{ id: 9, notes: [{ pitch: 60, start: 0 }] }],
});

describe("share", () => {
  it("keeps every unchanged part of an edited project", () => {
    const a = project();
    const b = project();
    b.revision = 2;
    b.tracks[1].bus.volume_db = -6;
    const s = share(a, b);
    expect(s).toEqual(b);
    expect(s).not.toBe(a);
    expect(s.tracks).not.toBe(a.tracks);
    expect(s.tracks[0]).toBe(a.tracks[0]);
    expect(s.tracks[1]).not.toBe(a.tracks[1]);
    expect(s.tracks[1].effects).toBe(a.tracks[1].effects);
    expect(s.clips).toBe(a.clips);
  });

  it("returns the previous value when nothing changed", () => {
    const a = project();
    expect(share(a, project())).toBe(a);
  });

  it("sees added, removed and reordered entries", () => {
    const a = project();
    const longer = { ...project(), tracks: [...project().tracks, { id: 3, name: "Keys", bus: { volume_db: 0, pan: 0 }, effects: [] }] };
    const s = share(a, longer);
    expect(s.tracks).toHaveLength(3);
    expect(s.tracks[0]).toBe(a.tracks[0]);
    const swapped = { ...project(), tracks: [project().tracks[1], project().tracks[0]] };
    const t = share(a, swapped);
    expect(t.tracks[0]).toEqual(a.tracks[1]);
    expect(t.tracks).not.toBe(a.tracks);
    const fewer = { ...project(), clips: [] };
    expect(share(a, fewer).clips).toEqual([]);
    // A key that went away (null-able fields are sent, but be safe).
    const { revision: _, ...noRevision } = project();
    expect(share(a, noRevision)).toEqual(noRevision);
  });

  it("takes the new value for a changed type", () => {
    expect(share({ a: [1] }, { a: { 0: 1 } })).toEqual({ a: { 0: 1 } });
    expect(share(null, { a: 1 })).toEqual({ a: 1 });
    expect(share([1, 2], [1, 2])).toEqual([1, 2]);
  });
});
