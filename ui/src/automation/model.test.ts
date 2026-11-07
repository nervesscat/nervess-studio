import { describe, expect, it } from "vitest";
import type { AutomationCommand, AutomationLane, DeviceInfo, Project, Track } from "../api/types";
import { copyRange, curveFromDrag, describeLane, lanesOf, laneTargets, masterTargets, pastePoints, removeRange, segmentAt, setCurve, writePoints } from "./model";

const info: DeviceInfo = {
  kind: "synth.x", name: "X", role: "instrument", category: "", description: "",
  params: [{ id: "cutoff", name: "Cutoff", group: "Filter", min: 20, max: 20000, default: 1000, unit: "hz", choices: [] }],
};
const track = {
  id: 1, name: "Lead", kind: "instrument", color: "", mute: false, solo: false, armed: false,
  instrument: { id: 5, kind: "synth.x", name: "synth.x", params: { cutoff: 2000 }, data: {}, bypass: false },
  bus: { volume_db: -3, pan: 0.2, effects: [] },
} as unknown as Track;
const lane = (points: [number, number, number?][], id = 9): AutomationLane => ({
  id, target: { type: "track_pan", track: 1 }, enabled: true,
  points: points.map(([beat, value, curve]) => ({ beat, value, ...(curve ? { curve } : {}) })),
});
const project = (automation: AutomationLane[]) =>
  ({ tracks: [track], master: { volume_db: 0, pan: 0, effects: [] }, automation }) as unknown as Project;

describe("shared automation model", () => {
  it("lists a track's lanes and the master's, and names what a lane drives", () => {
    const vol: AutomationLane = { id: 3, target: { type: "master_volume" }, enabled: true, points: [{ beat: 0, value: -6 }] };
    const p = project([lane([[0, 0]]), vol]);
    expect(lanesOf(p, [info], track).map((l) => l.target.label)).toEqual(["Pan"]);
    expect(lanesOf(p, [info], null).map((l) => l.lane.id)).toEqual([3]);
    expect(masterTargets(p.master, [info])[0].label).toBe("Volume");
    expect(describeLane(p, [info], lane([[0, 0]]))?.track?.name).toBe("Lead");
    expect(describeLane(p, [info], { ...vol, target: { type: "device_param", device: 99, param: "x" } })).toBeNull();
  });

  it("offers one send lane per send, named by its return and in dB", () => {
    const verb = { ...track, id: 2, name: "Verb", kind: "return", instrument: null, sends: undefined } as unknown as Track;
    const lead = { ...track, sends: [{ target: 2, level_db: -12, pre_fader: false }] } as Track;
    const targets = laneTargets(lead, [info], [lead, verb]);
    expect(targets.map((t) => t.label).slice(0, 3)).toEqual(["Volume", "Pan", "Send → Verb"]);
    const send = targets[2];
    expect(send.target).toEqual({ type: "send_level", track: 1, target: 2 });
    expect(send.current).toBe(-12);
    expect(send.format(-6)).toBe(targets[0].format(-6));
    expect(send.toNorm(-12)).toBe(targets[0].toNorm(-12));
    // Without the tracks it still lists the send.
    expect(laneTargets(lead, [info])[2].label).toBe("Send → track 2");
    // A send lane belongs to its track.
    const sendLane: AutomationLane = { id: 4, target: send.target, enabled: true, points: [{ beat: 0, value: -20 }] };
    const p = { ...project([sendLane]), tracks: [lead, verb] } as Project;
    expect(describeLane(p, [info], sendLane)?.track?.name).toBe("Lead");
    expect(lanesOf(p, [info], lead).map((l) => l.target.label)).toEqual(["Send → Verb"]);
  });

  it("bends a segment and finds the segment under a beat", () => {
    const l = lane([[0, -1], [4, 1], [8, 0]]);
    expect(segmentAt(l.points, 2)).toBe(0);
    expect(segmentAt(l.points, 5)).toBe(1);
    expect(segmentAt(l.points, 9)).toBe(-1);
    expect(setCurve(l, 0, 0.456)).toEqual({ type: "set_automation_points", lane: 9, points: [{ beat: 0, value: -1, curve: 0.46 }, l.points[1], l.points[2]] });
    // Straightening drops the field.
    const c = setCurve(lane([[0, -1, 0.5], [4, 1]]), 0, 0.01) as AutomationCommand;
    expect(c.type === "set_automation_points" && c.points[0]).toEqual({ beat: 0, value: -1 });
    // Dragging up bows the line up: a rise gets there early (curve < 0), a fall stays up (> 0).
    expect(curveFromDrag(0, -40, true)).toBeCloseTo(-0.5);
    expect(curveFromDrag(0, -40, false)).toBeCloseTo(0.5);
    expect(curveFromDrag(-0.9, 400, false)).toBe(-1);
  });

  it("copies a range and pastes it over the same span elsewhere", () => {
    const l = lane([[0, 0], [2, 0.5], [3, -0.5], [8, 1]]);
    const copied = copyRange(l, 2, 3);
    expect(copied).toEqual([{ beat: 0, value: 0.5 }, { beat: 1, value: -0.5 }]);
    expect(pastePoints(lane([[0, 0], [8.5, 1]]), l.target, copied, 8)).toEqual({
      type: "set_automation_points", lane: 9,
      points: [{ beat: 0, value: 0 }, { beat: 8, value: 0.5 }, { beat: 9, value: -0.5 }],
    });
    expect(pastePoints(null, l.target, copied, 4)).toEqual({ type: "add_automation_lane", target: l.target, points: [{ beat: 4, value: 0.5 }, { beat: 5, value: -0.5 }] });
    expect(pastePoints(l, l.target, [], 4)).toBeNull();
    expect(removeRange(l, 3, 1)).toEqual({ type: "remove_automation_points", lane: 9, from: 1, to: 3 });
  });

  it("writes a recorded move as the few points that draw it", () => {
    const pan = laneTargets(track, [info])[1];
    // A straight ramp sampled 50 times, then a hold: three points are enough.
    const samples = [...Array.from({ length: 50 }, (_, i) => ({ beat: 4 + i * 0.04, value: -1 + i * (2 / 49) })), { beat: 8, value: 1 }];
    const c = writePoints(null, pan, samples) as AutomationCommand | null;
    expect(c?.type).toBe("add_automation_lane");
    const pts = c?.type === "add_automation_lane" ? c.points! : [];
    expect(pts.length).toBeLessThanOrEqual(3);
    expect(pts[0]).toEqual({ beat: 4, value: -1 });
    expect(pts[pts.length - 1]).toEqual({ beat: 8, value: 1 });
    expect(writePoints(null, pan, [])).toBeNull();
  });
});
