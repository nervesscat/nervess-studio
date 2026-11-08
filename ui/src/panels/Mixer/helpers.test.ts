import { describe, expect, it } from "vitest";
import type { Device, Project, Track } from "../../api/types";
import { armToggleCommand, clearCommands, clickMode, dspBand, dspShare, dspText, monitorState, nudgeDb, outputCommand, outputOf, outputTargets, unityCommand, volumeNudgeCommand, insertDropCommands, dropIndex, isAudible, isClip, levelFrom, loadNarrow, meterTicks, muteCommands, NARROW_KEY, peakText, saveNarrow, soloCommands, tickLabel } from "./helpers";

const track = (id: number, solo = false, mute = false) => ({ id, solo, mute }) as Track;
const project = (...tracks: Track[]) => ({ tracks }) as Project;

describe("mixer helpers", () => {
  it("reads levels and treats stale frames as silence", () => {
    const frame = { tracks: { "3": [0.5, 0.25] as [number, number] }, master: [1, 1] as [number, number] };
    expect(levelFrom(frame, 1000, 1100, 3)).toEqual([0.5, 0.25]);
    expect(levelFrom(frame, 1000, 1100, "master")).toEqual([1, 1]);
    expect(levelFrom(frame, 1000, 1100, 7)).toBeNull();
    expect(levelFrom(frame, 1000, 2000, 3)).toBeNull();
    expect(levelFrom(null, 0, 0, 3)).toBeNull();
  });

  it("knows who is heard", () => {
    expect(isAudible(track(1), false)).toBe(true);
    expect(isAudible(track(1, false, true), false)).toBe(false);
    expect(isAudible(track(1), true)).toBe(false);
    expect(isAudible(track(1, true), true)).toBe(true);
  });

  it("solos exclusively and clears it on a second exclusive click", () => {
    const p = project(track(1, true), track(2), track(3));
    expect(soloCommands(p, 2, false)).toEqual([{ type: "set_track_solo", track: 2, solo: true }]);
    expect(soloCommands(p, 2, true)).toEqual([
      { type: "set_track_solo", track: 1, solo: false },
      { type: "set_track_solo", track: 2, solo: true },
    ]);
    expect(soloCommands(project(track(1, true), track(2)), 1, true)).toEqual([{ type: "set_track_solo", track: 1, solo: false }]);
  });

  it("mutes every other track exclusively", () => {
    expect(muteCommands(project(track(1), track(2, false, true)), 2, true)).toEqual([
      { type: "set_track_mute", track: 1, mute: true },
      { type: "set_track_mute", track: 2, mute: false },
    ]);
  });

  it("Alt-click sets every track to the clicked track's new state", () => {
    const p = project(track(1), track(2, true, true), track(3, false, true));
    expect(muteCommands(p, 1, "all")).toEqual([{ type: "set_track_mute", track: 1, mute: true }]);
    expect(muteCommands(p, 2, "all")).toEqual([
      { type: "set_track_mute", track: 2, mute: false },
      { type: "set_track_mute", track: 3, mute: false },
    ]);
    expect(soloCommands(p, 1, "all")).toEqual([
      { type: "set_track_solo", track: 1, solo: true },
      { type: "set_track_solo", track: 3, solo: true },
    ]);
    expect(soloCommands(p, 2, "all")).toEqual([{ type: "set_track_solo", track: 2, solo: false }]);
  });

  it("maps modifiers to click modes", () => {
    const e = (altKey = false, ctrlKey = false, metaKey = false) => ({ altKey, ctrlKey, metaKey });
    expect(clickMode(e())).toBe("single");
    expect(clickMode(e(false, true))).toBe("exclusive");
    expect(clickMode(e(false, false, true))).toBe("exclusive");
    expect(clickMode(e(true, true))).toBe("all");
  });
});

describe("strip order and peaks", () => {
  it("computes move_track indices for drops", () => {
    expect(dropIndex([1, 2, 3], 1, 3, true)).toBe(2);
    expect(dropIndex([1, 2, 3], 3, 1, false)).toBe(0);
    expect(dropIndex([1, 2, 3], 2, 2, false)).toBeNull();
    expect(dropIndex([1, 2, 3], 1, 2, false)).toBeNull();
  });

  it("formats peak readouts", () => {
    expect(peakText(0)).toBe("-inf");
    expect(peakText(1)).toBe("0.0");
    expect(peakText(2)).toBe("+6.0");
    expect(peakText(0.5)).toBe("-6.0");
  });
});

describe("slot names", () => {
  it("shows the kind's name when a device was left named as its kind", async () => {
    const { slotName } = await import("./helpers");
    const infos = [{ kind: "fx.chorus", name: "BBD Chorus" }] as never[];
    const dev = (name: string) => ({ id: 1, kind: "fx.chorus", name, params: {}, data: {}, bypass: false });
    expect(slotName(dev("fx.chorus"), infos)).toBe("BBD Chorus");
    expect(slotName(dev("Wide chorus"), infos)).toBe("Wide chorus");
    expect(slotName({ ...dev(""), kind: "clap:x" }, infos)).toBe("clap:x");
  });
});

describe("sends", () => {
  it("a knob at the bottom removes the send, anywhere else sets it", async () => {
    const { sendCommand, splitReturns } = await import("./helpers");
    expect(sendCommand(1, 9, -60, false)).toEqual({ type: "remove_send", track: 1, target: 9 });
    expect(sendCommand(1, 9, -12, true)).toEqual({ type: "set_send", track: 1, target: 9, level_db: -12, pre_fader: true });
    expect(sendCommand(1, 9, 20, false)).toMatchObject({ level_db: 6 });
    const t = (id: number, kind: string) => ({ id, kind }) as never;
    const s = splitReturns([t(1, "instrument"), t(2, "return"), t(3, "audio")]);
    expect(s.tracks.map((x: { id: number }) => x.id)).toEqual([1, 3]);
    expect(s.returns.map((x: { id: number }) => x.id)).toEqual([2]);
  });

  it("places meter ticks top-down on the meter's own scale", () => {
    const ticks = meterTicks(104);
    expect(ticks[0]).toEqual({ db: 6, y: 4 });
    expect(ticks[ticks.length - 1]).toEqual({ db: -60, y: 104 });
    expect(ticks.every((t, i) => i === 0 || t.y > ticks[i - 1].y)).toBe(true);
    expect(meterTicks(104, [0])[0].y).toBe(Math.round(4 + (6 / 66) * 100));
    expect(tickLabel(6)).toBe("+6");
    expect(tickLabel(-12)).toBe("-12");
  });

  it("calls a clip only over full scale", () => {
    expect(isClip(null)).toBe(false);
    expect(isClip([1, 1])).toBe(false);
    expect(isClip([0.5, 1.02])).toBe(true);
  });

  it("remembers narrow strips and survives broken storage", () => {
    const m = new Map<string, string>();
    const s = { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
    expect(loadNarrow(s)).toBe(false);
    saveNarrow(true, s);
    expect(m.get(NARROW_KEY)).toBe("1");
    expect(loadNarrow(s)).toBe(true);
    const broken = { getItem: () => { throw new Error("blocked"); }, setItem: () => { throw new Error("blocked"); } };
    expect(loadNarrow(broken)).toBe(false);
    expect(() => saveNarrow(true, broken)).not.toThrow();
    expect(loadNarrow(undefined)).toBe(false);
  });
});

describe("dragging inserts between strips", () => {
  const fx = (id: number, extra: Partial<Device> = {}) => ({ id, kind: "fx.delay", name: "Delay", params: { time: 0.25 }, data: {}, bypass: false, ...extra }) as Device;
  const p = {
    next_id: 50,
    tracks: [
      { id: 1, bus: { effects: [fx(10), fx(11, { bypass: true, sidechain: 2, data: { mode: "ping" } })] } },
      { id: 2, bus: { effects: [fx(20)] } },
    ],
    master: { effects: [fx(30)] },
  } as unknown as Project;

  it("moves to another chain, or reorders within its own", () => {
    expect(insertDropCommands(p, 11, 2, 0, false)).toEqual([{ type: "move_effect_to_track", device: 11, track: 2, index: 0 }]);
    expect(insertDropCommands(p, 30, 1, 2, false)).toEqual([{ type: "move_effect_to_track", device: 30, track: 1, index: 2 }]);
    expect(insertDropCommands(p, 10, null, 1, false)).toEqual([{ type: "move_effect_to_track", device: 10, track: null, index: 1 }]);
    expect(insertDropCommands(p, 10, 1, 2, false)).toEqual([{ type: "move_effect", device: 10, index: 1 }]);
    expect(insertDropCommands(p, 10, 1, 1, false)).toEqual([]);
    expect(insertDropCommands(p, 99, 2, 0, false)).toEqual([]);
    expect(insertDropCommands(p, 10, 77, 0, false)).toEqual([]);
  });

  it("copies with Alt as one batch that gives the copy the original's settings", () => {
    expect(insertDropCommands(p, 11, 2, 1, true)).toEqual([
      { type: "add_effect", track: 2, kind: "fx.delay", name: "Delay", index: 1 },
      { type: "set_params", device: 50, params: { time: 0.25 } },
      { type: "set_device_data", device: 50, key: "mode", value: "ping" },
      { type: "set_bypass", device: 50, bypass: true },
    ]);
    const toMaster = insertDropCommands(p, 11, null, 0, true);
    expect(toMaster[0]).toMatchObject({ type: "add_effect", track: null });
    expect(toMaster).toContainEqual({ type: "set_sidechain", device: 50, source: 2 });
  });
});

describe("track DSP readout", () => {
  const frame = { tracks: {}, master: [0, 0] as [number, number], dsp: { "3": 0.123, "4": 0.004 } };
  it("reads a fresh frame's share and ignores stale ones", () => {
    expect(dspShare(frame, 1000, 1100, 3)).toBe(0.123);
    expect(dspShare(frame, 1000, 5000, 3)).toBe(0);
    expect(dspShare(frame, 1000, 1100, 9)).toBe(0);
    expect(dspShare(null, 0, 0, 3)).toBe(0);
  });
  it("formats and bands it", () => {
    expect(dspText(0.123)).toBe("12%");
    expect(dspText(0.004)).toBe("<1%");
    expect(dspText(0)).toBe("");
    expect([dspBand(0.05), dspBand(0.2), dspBand(0.4)]).toEqual(["low", "mid", "high"]);
  });
});

describe("monitor switch", () => {
  const io = (audio_input: unknown, monitoring: boolean) => ({ audio_input, monitoring });
  it("shows on armed audio tracks only, and follows the studio", () => {
    expect(monitorState({ kind: "instrument", armed: true }, io({}, false))).toBe("hidden");
    expect(monitorState({ kind: "audio", armed: false }, io({}, false))).toBe("hidden");
    expect(monitorState({ kind: "audio", armed: true }, null)).toBe("hidden");
    expect(monitorState({ kind: "audio", armed: true }, io(null, false))).toBe("no-input");
    expect(monitorState({ kind: "audio", armed: true }, io({ device: "x" }, true))).toBe("on");
    expect(monitorState({ kind: "audio", armed: true }, io({ device: "x" }, false))).toBe("off");
  });
});

describe("mixer output routing", () => {
  const t = (id: number, kind: Track["kind"], group: number | null = null) => ({ id, name: `T${id}`, kind, group }) as Track;
  // G1 holds A and G2; G2 holds B. G3 stands alone. R is a return.
  const tracks = [t(1, "group"), t(2, "instrument", 1), t(3, "group", 1), t(4, "audio", 3), t(5, "group"), t(6, "return")];
  const ids = (xs: Track[]) => xs.map((x) => x.id);

  it("offers every group to a plain track", () => {
    expect(ids(outputTargets(tracks, 2))).toEqual([1, 3, 5]);
    expect(outputOf(tracks, 4)).toBe(3);
  });

  it("never offers a group itself or its descendants", () => {
    expect(ids(outputTargets(tracks, 1))).toEqual([5]);
    expect(ids(outputTargets(tracks, 3))).toEqual([1, 5]);
    expect(outputCommand(tracks, 1, 3)).toBeNull();
    expect(outputCommand(tracks, 1, 1)).toBeNull();
  });

  it("keeps returns on the master", () => {
    expect(outputTargets(tracks, 6)).toEqual([]);
    expect(outputCommand(tracks, 6, 5)).toBeNull();
    expect(outputOf(tracks, 6)).toBeNull();
  });

  it("routes as set_track_group, and not when nothing changes", () => {
    expect(outputCommand(tracks, 2, 5)).toEqual({ type: "set_track_group", track: 2, group: 5 });
    expect(outputCommand(tracks, 2, null)).toEqual({ type: "set_track_group", track: 2, group: null });
    expect(outputCommand(tracks, 2, 1)).toBeNull();
    expect(outputCommand(tracks, 5, null)).toBeNull();
  });
});

describe("mixer keys", () => {
  const vt = (id: number, volume_db: number, extra: Partial<Track> = {}) => ({ id, kind: "instrument", solo: false, mute: false, armed: false, bus: { volume_db }, ...extra }) as Track;

  it("nudges within the fader's range, to 0.1 dB", () => {
    expect(nudgeDb(0, 1)).toBe(1);
    expect(nudgeDb(-3.2, -0.1)).toBe(-3.3);
    expect(nudgeDb(0.1 + 0.2, 0.1)).toBe(0.4);
    expect(nudgeDb(5.5, 1)).toBe(6);
    expect(nudgeDb(6, 1)).toBeNull();
    expect(nudgeDb(-144, 1)).toBe(-89);
    expect(nudgeDb(-89.5, -1)).toBe(-144);
    expect(nudgeDb(-144, -1)).toBeNull();
  });

  it("turns key presses into one command each", () => {
    const p = project(vt(1, -6), vt(2, 0, { kind: "return" }));
    expect(volumeNudgeCommand(p, 1, 1)).toEqual({ type: "set_track_volume", track: 1, volume_db: -5 });
    expect(volumeNudgeCommand(p, 9, 1)).toBeNull();
    expect(unityCommand(p, 1)).toEqual({ type: "set_track_volume", track: 1, volume_db: 0 });
    expect(unityCommand(p, 2)).toBeNull();
    expect(armToggleCommand(p, 1)).toEqual({ type: "set_track_armed", track: 1, armed: true });
    expect(armToggleCommand(p, 2)).toBeNull();
  });

  it("clears every solo or mute", () => {
    const p = project(track(1, true, true), track(2), track(3, true));
    expect(clearCommands(p, "solo")).toEqual([
      { type: "set_track_solo", track: 1, solo: false },
      { type: "set_track_solo", track: 3, solo: false },
    ]);
    expect(clearCommands(p, "mute")).toEqual([{ type: "set_track_mute", track: 1, mute: false }]);
    expect(clearCommands(project(track(1)), "mute")).toEqual([]);
  });
});
