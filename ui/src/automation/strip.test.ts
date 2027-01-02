import { beforeEach, describe, expect, it } from "vitest";
import type { Project } from "../api/types";
import { useStudio } from "../store";
import { showLane, trackOfTarget, useStrip } from "./strip";

const bus = (ids: number[] = []) => ({ volume_db: 0, pan: 0, effects: ids.map((id) => ({ id, kind: "fx.delay", name: "Delay", params: {} })) });
const project = {
  tracks: [
    { id: 1, name: "Pad", kind: "instrument", instrument: { id: 10, kind: "synth.poly", name: "Poly", params: {} }, bus: bus([11]) },
    { id: 2, name: "Bass", kind: "instrument", instrument: null, bus: bus() },
  ],
  master: bus([20]),
  clips: [],
} as unknown as Project;

describe("Automate, from a knob's menu", () => {
  beforeEach(() => {
    useStudio.setState({ project, selectedTrack: 2 });
    useStrip.setState({ open: false, master: false, pending: {} });
  });

  it("finds the track a knob belongs to, null for the master", () => {
    expect(trackOfTarget(project, { type: "device_param", device: 11, param: "mix" })).toBe(1);
    expect(trackOfTarget(project, { type: "device_param", device: 20, param: "mix" })).toBeNull();
    expect(trackOfTarget(project, { type: "device_param", device: 99, param: "mix" })).toBeUndefined();
  });

  it("opens the strip on that track with the lane ready to draw in", () => {
    showLane({ type: "device_param", device: 10, param: "cutoff" });
    expect(useStudio.getState().selectedTrack).toBe(1);
    expect(useStrip.getState()).toMatchObject({ open: true, master: false, pending: { 1: ["dev:10:cutoff"] } });
  });

  it("shows the master's lanes for a knob on the master", () => {
    showLane({ type: "master_volume" });
    expect(useStrip.getState()).toMatchObject({ open: true, master: true, pending: { master: ["master"] } });
  });
});
