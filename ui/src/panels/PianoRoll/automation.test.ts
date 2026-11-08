import { describe, expect, it } from "vitest";
import type { AutomationLane, DeviceInfo, Project, Track } from "../../api/types";
import { addPoint, automatedKeys, laneOf, laneTargets, movePoint, pointsInClip, removePoint, valueAt } from "./automation";

const info: DeviceInfo = {
  kind: "synth.x", name: "X", role: "instrument", category: "", description: "",
  params: [{ id: "cutoff", name: "Cutoff", group: "Filter", min: 20, max: 20000, default: 1000, unit: "hz", choices: [] }],
};
const track = {
  id: 1, name: "Lead", kind: "instrument", color: "", mute: false, solo: false, armed: false,
  instrument: { id: 5, kind: "synth.x", name: "synth.x", params: { cutoff: 2000 }, data: {}, bypass: false },
  bus: { volume_db: -3, pan: 0.2, effects: [] },
} as Track;
const lane = (points: [number, number, number?][]): AutomationLane => ({
  id: 9, target: { type: "device_param", device: 5, param: "cutoff" }, enabled: true,
  points: points.map(([beat, value, curve]) => ({ beat, value, ...(curve ? { curve } : {}) })),
});

describe("automation lane model", () => {
  it("offers volume, pan and every device param, with their scales", () => {
    const t = laneTargets(track, [info]);
    expect(t.map((x) => x.label)).toEqual(["Volume", "Pan", "X: Filter Cutoff"]);
    expect(t[2].current).toBe(2000);
    expect(t[2].toNorm(20000)).toBeCloseTo(1);
    expect(t[2].fromNorm(0.5)).toBeCloseTo(Math.sqrt(20 * 20000)); // log scale for Hz
    expect(t[0].fromNorm(0)).toBe(-144); // silence, never -Infinity
    expect(t[1].fromNorm(1)).toBe(1);
  });

  it("finds a target's lane and marks automated targets", () => {
    const project = { automation: [lane([[0, 100]])] } as unknown as Project;
    const t = laneTargets(track, [info]);
    expect(laneOf(project, t[2].target)?.id).toBe(9);
    expect(laneOf(project, t[0].target)).toBeNull();
    expect([...automatedKeys(project, t)]).toEqual(["dev:5:cutoff"]);
  });

  it("interpolates like the engine: held outside, curved inside", () => {
    const ps = lane([[4, 0, 1], [8, 1]]).points;
    expect(valueAt(ps, 0, 5)).toBe(0);
    expect(valueAt(ps, 10, 5)).toBe(1);
    expect(valueAt(ps, 6, 5)).toBeCloseTo(Math.pow(0.5, 4));
    expect(valueAt([], 6, 5)).toBe(5);
  });

  it("edits as commands: first point makes the lane, last point removes it", () => {
    const target = { type: "track_volume", track: 1 } as const;
    expect(addPoint(null, target, { beat: 2.0000001, value: -6, curve: 0 })).toEqual({ type: "add_automation_lane", target, points: [{ beat: 2, value: -6 }] });
    const l = lane([[0, 100], [4, 200]]);
    expect(addPoint(l, l.target, { beat: 2, value: 1, curve: 0 })).toEqual({ type: "add_automation_point", lane: 9, point: { beat: 2, value: 1 } });
    expect(movePoint(l, 0, { beat: 6, value: 300, curve: 0 })).toEqual({ type: "set_automation_points", lane: 9, points: [{ beat: 4, value: 200 }, { beat: 6, value: 300 }] });
    expect(removePoint(l, 1)).toEqual({ type: "set_automation_points", lane: 9, points: [{ beat: 0, value: 100 }] });
    expect(removePoint(lane([[0, 1]]), 0)).toEqual({ type: "remove_automation_lane", lane: 9 });
  });

  it("shows only the points inside the clip, in clip time", () => {
    expect(pointsInClip(lane([[2, 1], [5, 2], [12, 3]]), 4, 4)).toEqual([{ index: 1, beat: 1, value: 2 }]);
  });
});
