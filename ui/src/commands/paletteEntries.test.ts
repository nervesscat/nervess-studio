import { describe, expect, it } from "vitest";
import type { Device, DeviceInfoWithPresets, ParamInfo, Project } from "../api/types";
import { devicePresetEntries, findDevice, selectedPresetEntries, trackEntries } from "./paletteEntries";

const param = (id: string, def = 0.5): ParamInfo => ({ id, name: id, min: 0, max: 1, default: def, unit: "normal", choices: [], group: "" });
const info = {
  kind: "synth.test",
  name: "Test",
  role: "instrument",
  category: "Synths",
  description: "",
  params: [param("a"), param("b")],
  presets: [
    { name: "Init", tags: [], params: [] },
    { name: "Bright", tags: [], params: [["a", 1]] },
  ],
} as unknown as DeviceInfoWithPresets;
const dev = (id: number, params: Record<string, number> = {}): Device => ({ id, kind: "synth.test", name: "Lead", params, data: {}, bypass: false });
const project = {
  tracks: [
    { id: 1, instrument: dev(10), bus: { volume_db: 0, pan: 0, effects: [] } },
    { id: 2, instrument: null, bus: { volume_db: 0, pan: 0, effects: [{ ...dev(20), kind: "fx.x" }] } },
  ],
  master: { volume_db: 0, pan: 0, effects: [{ ...dev(30), kind: "fx.y" }] },
} as unknown as Project;

describe("palette entries", () => {
  it("adds every kind of track after the selected one", () => {
    const e = trackEntries(project, 1);
    expect(e.map((x) => x.label)).toEqual(["Add track: Instrument", "Add track: Audio", "Add track: Return bus", "Add track: Group"]);
    expect(e[1].act).toEqual({ do: "run", commands: [{ type: "add_track", name: "", kind: "audio", color: null, index: 1 }], selectCreated: "track" });
    const end = trackEntries(project, null)[0].act;
    expect(end.do === "run" && end.commands[0]).toMatchObject({ index: null });
  });

  it("offers each device with each of its presets", () => {
    expect(devicePresetEntries([info]).map((e) => e.label)).toEqual(["Add instrument: Test — Init", "Add instrument: Test — Bright"]);
    expect(devicePresetEntries([info])[1].act).toEqual({ do: "addDevice", kind: "synth.test", role: "instrument", preset: "Bright" });
  });

  it("finds instruments and effects on tracks and the master", () => {
    expect(findDevice(project, 10)?.id).toBe(10);
    expect(findDevice(project, 20)?.kind).toBe("fx.x");
    expect(findDevice(project, 30)?.kind).toBe("fx.y");
    expect(findDevice(project, 99)).toBeNull();
    expect(findDevice(null, 10)).toBeNull();
  });

  it("applies a preset to the selected device, skipping the one it is already on", () => {
    // Device 10 sits at the defaults, which is "Init".
    const e = selectedPresetEntries(project, [info], 10);
    expect(e.map((x) => x.label)).toEqual(["Preset (Lead): Bright"]);
    expect(e[0].act).toMatchObject({
      do: "run",
      commands: [{ type: "set_params", device: 10, params: { a: 1 } }],
      taste: { what: "preset_load", detail: { device: 10, preset: "Bright" } },
    });
    expect(selectedPresetEntries(project, [info], null)).toEqual([]);
  });
});
