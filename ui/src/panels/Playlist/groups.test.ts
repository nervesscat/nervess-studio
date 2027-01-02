import { describe, expect, it } from "vitest";
import type { Track } from "../../api/types";
import {
  ancestors,
  descendants,
  reorderCommands,
  silencedTracks,
  trackRows,
  ungroupCommands,
} from "./groups";

const track = (
  id: number,
  kind: Track["kind"] = "instrument",
  group?: number,
): Track => ({
  id,
  name: `T${id}`,
  kind,
  color: "#888888",
  instrument: null,
  bus: { volume_db: 0, pan: 0, effects: [] },
  mute: false,
  solo: false,
  armed: false,
  ...(group != null ? { group } : {}),
});

// 1 Drums (group) > 2 Kick, 4 Hats (group) > 5 Open; 3 Bass at the top level.
const tracks = [
  track(1, "group"),
  track(2, "instrument", 1),
  track(3),
  track(4, "group", 1),
  track(5, "instrument", 4),
];

describe("track groups", () => {
  it("lists each group's tracks under it, nested", () => {
    const rows = trackRows(tracks);
    expect(rows.map((r) => [r.track.id, r.depth])).toEqual([
      [1, 0],
      [2, 1],
      [4, 1],
      [5, 2],
      [3, 0],
    ]);
    expect(rows[0].children).toBe(2);
    expect(ancestors(tracks, 5)).toEqual([4, 1]);
    expect(descendants(tracks, 1).sort()).toEqual([2, 4, 5]);
  });

  it("hides the tracks of a collapsed group and survives a loop", () => {
    expect(trackRows(tracks, new Set([1])).map((r) => r.track.id)).toEqual([
      1, 3,
    ]);
    const loop = [track(1, "group", 2), track(2, "group", 1)];
    expect(trackRows(loop).length).toBe(2);
    expect(ancestors(loop, 1)).toEqual([2]);
  });

  it("drags a track into the group of the row it lands on", () => {
    const rows = trackRows(tracks);
    // Bass (row 4) up onto Kick (row 1): joins Drums, takes Kick's place.
    expect(reorderCommands(tracks, rows, 4, 1)).toEqual([
      { type: "set_track_group", track: 3, group: 1 },
      { type: "move_track", track: 3, index: 1 },
    ]);
    // Kick down past the Hats header: into Hats.
    expect(reorderCommands(tracks, rows, 1, 2)[0]).toEqual({
      type: "set_track_group",
      track: 2,
      group: 4,
    });
    // Drums never goes inside its own Hats group.
    expect(
      reorderCommands(tracks, rows, 0, 3).some(
        (c) => c.type === "set_track_group",
      ),
    ).toBe(false);
  });

  it("ungroups into the outer group, then removes the group", () => {
    expect(ungroupCommands(tracks, 4)).toEqual([
      { type: "set_track_group", track: 5, group: 1 },
      { type: "remove_track", track: 4 },
    ]);
    expect(ungroupCommands(tracks, 2)).toEqual([]);
  });
});

describe("silenced tracks", () => {
  it("follows group mute and solo like the engine", () => {
    const muted = tracks.map((t) => (t.id === 1 ? { ...t, mute: true } : t));
    expect([...silencedTracks(muted)].sort()).toEqual([2, 4, 5]);
    const soloKick = tracks.map((t) => (t.id === 2 ? { ...t, solo: true } : t));
    expect([...silencedTracks(soloKick)].sort()).toEqual([3, 4, 5]);
    const soloDrums = tracks.map((t) =>
      t.id === 1 ? { ...t, solo: true } : t,
    );
    expect([...silencedTracks(soloDrums)]).toEqual([3]);
  });

  const set = (list: Track[], id: number, patch: Partial<Track>) => list.map((t) => (t.id === id ? { ...t, ...patch } : t));
  const silent = (list: Track[], vcas?: Parameters<typeof silencedTracks>[1]) => [...silencedTracks(list, vcas)].sort();

  it("hears a solo-safe track, and what is in a safe group, through another solo", () => {
    const solo = set(tracks, 3, { solo: true });
    expect(silent(solo)).toEqual([1, 2, 4, 5]);
    expect(silent(set(solo, 2, { solo_safe: true }))).toEqual([4, 5]);
    expect(silent(set(solo, 1, { solo_safe: true }))).toEqual([]);
    // Safe alone silences nobody.
    expect(silent(set(tracks, 2, { solo_safe: true }))).toEqual([]);
  });

  it("keeps the returns through a track's solo, and silences the tracks for a return's", () => {
    const withReturns = [...tracks, track(6, "return"), track(7, "return")];
    expect(silent(set(withReturns, 3, { solo: true }))).toEqual([1, 2, 4, 5]);
    expect(silent(set(withReturns, 6, { solo: true }))).toEqual([1, 2, 3, 4, 5, 7]);
  });

  it("follows the mute of a VCA, also through a group on it", () => {
    const vcas = [{ id: 9, name: "Rhythm", color: "#888888", volume_db: 0, mute: true }] as Parameters<typeof silencedTracks>[1];
    expect(silent(set(tracks, 3, { vca: 9 }), vcas)).toEqual([3]);
    expect(silent(set(tracks, 4, { vca: 9 }), vcas)).toEqual([4, 5]);
  });
});
