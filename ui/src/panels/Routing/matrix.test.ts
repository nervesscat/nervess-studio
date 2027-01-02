import { describe, expect, it } from "vitest";
import type { DeviceInfo, Project, Track } from "../../api/types";
import { ancestors, canOutputTo, columns, keyed, outputClick, rows, sendClick } from "./matrix";

const track = (id: number, kind: Track["kind"], extra: Partial<Track> = {}): Track => ({
  id,
  name: `T${id}`,
  kind,
  color: "#888",
  instrument: null,
  bus: { volume_db: 0, pan: 0, effects: [] },
  mute: false,
  solo: false,
  armed: false,
  ...extra,
});

const project = (tracks: Track[]): Project =>
  ({ tracks, master: { volume_db: 0, pan: 0, effects: [] } }) as unknown as Project;

describe("routing matrix", () => {
  const outer = track(1, "group");
  const inner = track(2, "group", { group: 1 });
  const kick = track(3, "instrument", { group: 2, sends: [{ target: 4, level_db: -6, pre_fader: false }] });
  const hall = track(4, "return");
  const p = project([outer, inner, kick, hall]);

  it("lists groups and returns as columns and indents rows by depth", () => {
    const c = columns(p);
    expect(c.groups.map((g) => g.id)).toEqual([1, 2]);
    expect(c.returns.map((r) => r.id)).toEqual([4]);
    expect(rows(p).map((r) => r.depth)).toEqual([0, 1, 2, 0]);
    expect(ancestors(p, 3)).toEqual([2, 1]);
  });

  it("does not offer a group inside itself, or a return in any group", () => {
    expect(canOutputTo(p, outer, 2)).toBe(false);
    expect(canOutputTo(p, outer, 1)).toBe(false);
    expect(canOutputTo(p, hall, 1)).toBe(false);
    expect(canOutputTo(p, kick, 1)).toBe(true);
    expect(canOutputTo(p, outer, null)).toBe(true);
  });

  it("routes outputs and toggles sends", () => {
    expect(outputClick(p, kick, 1)).toEqual({ type: "set_track_group", track: 3, group: 1 });
    expect(outputClick(p, kick, 2)).toBeNull();
    expect(sendClick(kick, 4, "add")).toBeNull();
    expect(sendClick(kick, 4, "remove")).toEqual({ type: "remove_send", track: 3, target: 4 });
    expect(sendClick(kick, 4, "flip")).toEqual({ type: "set_send", track: 3, target: 4, level_db: -6, pre_fader: true });
    expect(sendClick(inner, 4, "add")).toMatchObject({ type: "set_send", track: 2, target: 4, pre_fader: false });
    expect(sendClick(hall, 4, "add")).toBeNull();
  });

  it("lists the effects that can listen to another track, and those that do", () => {
    const fx = (id: number, kind: string, sidechain?: number) => ({ id, kind, name: kind, params: {}, data: {}, bypass: false, sidechain });
    const q = project([kick, track(5, "instrument", { bus: { volume_db: 0, pan: 0, effects: [fx(8, "fx.eq"), fx(9, "fx.compressor"), fx(10, "clap:unknown", 3)] } })]);
    const devices = [{ kind: "fx.compressor", sidechain: true }, { kind: "fx.eq" }] as DeviceInfo[];
    expect(keyed(q, 5, devices).map((d) => d.id)).toEqual([9, 10]);
    expect(keyed(q, null, devices)).toEqual([]);
  });
});
