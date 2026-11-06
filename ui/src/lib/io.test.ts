import { describe, expect, it } from "vitest";
import type { DeviceInfo, Project } from "../api/types";
import { describeCc, describeTarget, liveNoteTrack, mappingFor, quantizeIndex, sameTarget } from "./io";

const bus = (effects: Project["master"]["effects"] = []) => ({ volume_db: 0, pan: 0, effects });
const project = {
  tracks: [
    { id: 1, name: "Lead", kind: "instrument", color: "", instrument: { id: 10, kind: "synth.poly", name: "Poly", params: {}, data: {}, bypass: false }, bus: bus([{ id: 11, kind: "fx.delay", name: "Echo", params: {}, data: {}, bypass: false }]), mute: false, solo: false, armed: false },
    { id: 2, name: "Vox", kind: "audio", color: "", instrument: null, bus: bus(), mute: false, solo: false, armed: true },
  ],
  master: bus(),
  midi_mappings: [{ id: 5, channel: null, cc: 7, target: { type: "track_volume", track: 1 }, min: 0, max: 1 }],
} as unknown as Project;
const devices = [{ kind: "synth.poly", name: "Poly", params: [{ id: "cutoff", name: "Cutoff" }] }] as unknown as DeviceInfo[];

describe("mapping targets", () => {
  it("describes params by device and param name, and mixer controls by track", () => {
    expect(describeTarget({ type: "param", device: 10, param: "cutoff" }, project, devices)).toBe("Lead · Poly · Cutoff");
    expect(describeTarget({ type: "param", device: 11, param: "time" }, project, devices)).toBe("Lead · Echo · time");
    expect(describeTarget({ type: "bypass", device: 11 }, project, devices)).toBe("Lead · Echo · on/off");
    expect(describeTarget({ type: "track_pan", track: 2 }, project, devices)).toBe("Vox pan");
    expect(describeTarget({ type: "param", device: 99, param: "x" }, project, devices)).toBe("device #99 · x");
    expect(describeTarget({ type: "master_volume" }, project, devices)).toBe("Master volume");
  });

  it("matches targets and shows CCs 1-based", () => {
    expect(sameTarget({ type: "param", device: 10, param: "cutoff" }, { type: "param", device: 10, param: "cutoff" })).toBe(true);
    expect(sameTarget({ type: "param", device: 10, param: "cutoff" }, { type: "param", device: 10, param: "res" })).toBe(false);
    expect(sameTarget({ type: "track_mute", track: 1 }, { type: "track_solo", track: 1 })).toBe(false);
    expect(mappingFor(project.midi_mappings, { type: "track_volume", track: 1 })?.id).toBe(5);
    expect(describeCc({ cc: 74, channel: 0 })).toBe("CC 74 · ch 1");
    expect(describeCc({ cc: 7, channel: null })).toBe("CC 7 · any ch");
  });
});

describe("live notes and quantise", () => {
  it("go to the armed instrument tracks, else the selected instrument track", () => {
    // Only an audio track is armed: the selected instrument track gets the notes.
    expect(liveNoteTrack(project, 1)).toBe(1);
    expect(liveNoteTrack(project, 2)).toBeUndefined();
    const armed = { ...project, tracks: project.tracks.map((t) => ({ ...t, armed: t.id === 1 })) };
    expect(liveNoteTrack(armed, 1)).toBeUndefined();
  });
  it("finds the grid option for a server value", () => {
    expect(quantizeIndex(null)).toBe(0);
    expect(quantizeIndex(0.25)).toBe(3);
    expect(quantizeIndex(0.3333333)).toBe(6);
  });
});
