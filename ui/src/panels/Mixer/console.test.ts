import { describe, expect, it } from "vitest";
import { silencedTracks } from "../Playlist/groups";
import type { MixerScene, Project, Track } from "../../api/types";
import { spilledVca, spillTracks, clearSoloCommands, linkedMuteCommands, linkedSoloCommands, linkedTracks, linkedVolumeCommands, linkLetter, parseWidth, sceneChanges, vcaMembers } from "./console";

const track = (id: number, extra: Partial<Track> = {}): Track =>
  ({ id, name: `T${id}`, kind: "instrument", mute: false, solo: false, bus: { volume_db: 0, pan: 0, effects: [] }, ...extra }) as Track;
const project = (...tracks: Track[]) => ({ tracks, master: { volume_db: 0, pan: 0, effects: [] } }) as unknown as Project;
const vol = (id: number, volume_db: number) => track(id, { bus: { volume_db, pan: 0, effects: [] } });

describe("console helpers", () => {
  it("moves a link group by the same dB, clamped to the fader", () => {
    const p = project({ ...vol(1, -6), link: 0 }, { ...vol(2, 3), link: 0 }, vol(3, -10), { ...vol(4, -20), link: 1 });
    expect(linkedTracks(p, 1).map((t) => t.id)).toEqual([1, 2]);
    expect(linkedVolumeCommands(p, 1, -2)).toEqual([
      { type: "set_track_volume", track: 1, volume_db: -2 },
      { type: "set_track_volume", track: 2, volume_db: 6 },
    ]);
    expect(linkedVolumeCommands(p, 3, -4)).toEqual([{ type: "set_track_volume", track: 3, volume_db: -4 }]);
  });

  it("mutes and solos a link group together on a plain click", () => {
    const p = project(track(1, { link: 2 }), track(2, { link: 2, mute: true }), track(3));
    expect(linkedMuteCommands(p, 1, "single")).toEqual([{ type: "set_track_mute", track: 1, mute: true }]);
    expect(linkedSoloCommands(p, 2, "single")).toEqual([
      { type: "set_track_solo", track: 2, solo: true },
      { type: "set_track_solo", track: 1, solo: true },
    ]);
    // Exclusive clicks keep their own meaning.
    expect(linkedSoloCommands(p, 3, "single")).toEqual([{ type: "set_track_solo", track: 3, solo: true }]);
  });

  it("clears solos and hears solo-safe tracks through them", () => {
    const p = project(track(1, { solo: true }), track(2, { solo_safe: true }), track(3));
    expect(clearSoloCommands(p)).toEqual([{ type: "set_track_solo", track: 1, solo: false }]);
    expect([...silencedTracks(p.tracks)]).toEqual([3]);
  });

  it("names link groups, lists VCA members and reads typed widths", () => {
    expect(linkLetter(0)).toBe("A");
    expect(vcaMembers(project(track(1, { vca: 9 }), track(2)), 9).map((t) => t.id)).toEqual([1]);
    expect(parseWidth("150%")).toBe(1.5);
    expect(parseWidth("80")).toBe(0.8);
    expect(parseWidth("1.2")).toBe(1.2);
    expect(parseWidth("999")).toBe(2);
    expect(parseWidth("wide")).toBeNull();
  });

  it("counts what a scene recall would change", () => {
    const p = project(vol(1, -3), vol(2, 0));
    const strip = (t: number, volume_db: number) => ({ track: t, volume_db, pan: 0, mute: false, solo: false, trim_db: 0, phase_invert: false, width: 1 });
    const scene: MixerScene = { id: 5, name: "A", master_db: 0, strips: [strip(1, -3), strip(2, -6), strip(99, 0)] };
    expect(sceneChanges(p, scene)).toBe(1);
    expect(sceneChanges(p, { ...scene, strips: [strip(1, -3)], master_db: -1 })).toBe(1);
    expect(sceneChanges(p, { ...scene, strips: [strip(1, -3), strip(2, 0)] })).toBe(0);
  });

  it("spills a VCA: its tracks, their groups and the returns", () => {
    const tracks = [track(1, { kind: "group" }), track(2, { vca: 7, group: 1 }), track(3), track(4, { kind: "return" }), track(5, { vca: 8 })];
    expect(spillTracks(tracks, 7).map((t) => t.id)).toEqual([1, 2, 4]);
    expect(spillTracks(tracks, null)).toHaveLength(5);
    const vca = (id: number) => ({ id, name: `VCA ${id}`, volume_db: 0, mute: false });
    const p = { ...project(...tracks), vcas: [vca(7), vca(9)] } as Project;
    expect(spilledVca(p, 7)).toBe(7);
    expect(spilledVca(p, 9)).toBeNull(); // no track on it: the mixer shows them all
    expect(spilledVca(p, 6)).toBeNull();
  });
});
