import { describe, expect, it } from "vitest";
import type { AutomationCommand, AutomationLane, DeviceInfo, Project, Track } from "../api/types";
import { copyRange, curveFromDrag, describeLane, ease, lanesOf, laneTargets, masterTargets, pastePoints, removeRange, secondPress, segmentAt, setCurve, setShape, SEGMENT_SHAPES, valueAt, writePoints } from "./model";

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

  it("lists a device's params under its name, and tells two of one name apart", () => {
    const fx = { id: 7, kind: "synth.x", name: "X", params: {}, data: {}, bypass: false };
    const t = { ...track, bus: { volume_db: 0, pan: 0, effects: [fx] } } as unknown as Track;
    expect(laneTargets(t, [info]).map((x) => `${x.group}/${x.short}`)).toEqual(["Track/Volume", "Track/Pan", "X/Filter Cutoff", "X 2/Filter Cutoff"]);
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

describe("segment shapes", () => {
  it("ease follows studio-core's CurveShape::ease", () => {
    for (const { shape } of SEGMENT_SHAPES.filter((s) => s.shape !== "step")) {
      for (const c of [-1, -0.4, 0, 0.5, 1]) {
        expect(ease(shape, c, 0)).toBeCloseTo(0, 6);
        expect(ease(shape, c, 1)).toBeCloseTo(1, 5);
        let last = 0;
        for (let i = 1; i <= 50; i++) {
          const v = ease(shape, c, i / 50);
          expect(v).toBeGreaterThanOrEqual(last - 1e-6);
          last = v;
        }
      }
    }
    expect(ease("step", 0, 0.99)).toBe(0);
    expect(ease("bezier", 0, 0.3)).toBeCloseTo(0.3, 6);
    expect(ease("exponential", 0, 0.2)).toBeCloseTo((1 - Math.exp(-1)) / (1 - Math.exp(-5)), 6);
    expect(ease("s_curve", 0.7, 0.5)).toBeCloseTo(0.5, 6);
    expect(ease("linear", 0.5, 0.5)).toBeCloseTo(0.25, 6);
  });

  it("valueAt plays each segment's shape; a step holds until the next point", () => {
    const pts = [
      { beat: 0, value: 0, shape: "step" as const },
      { beat: 2, value: 10, shape: "s_curve" as const },
      { beat: 4, value: 20 },
    ];
    expect(valueAt(pts, 1.99, 0)).toBe(0);
    expect(valueAt(pts, 2, 0)).toBe(10);
    expect(valueAt(pts, 3, 0)).toBeCloseTo(15, 6);
    expect(valueAt(pts, 2.5, 0)).toBeLessThan(12.5);
  });

  it("setShape sets one segment and keeps the shape out of the JSON when linear", () => {
    const l = lane([[0, -6], [4, 0, 0.3]]);
    expect(setShape(l, 0, "exponential")).toEqual({ type: "set_automation_points", lane: 9, points: [{ beat: 0, value: -6, shape: "exponential" }, l.points[1]] });
    expect(setShape(l, 1, "linear")).toEqual({ type: "set_automation_points", lane: 9, points: [l.points[0], { beat: 4, value: 0, curve: 0.3 }] });
  });
});

describe("a double click on a lane", () => {
  it("makes one point, and two slow or distant clicks make two", () => {
    const last = { current: null };
    expect(secondPress(last, 100, 20, 1000)).toBe(false);
    expect(secondPress(last, 101, 21, 1150)).toBe(true);
    expect(secondPress(last, 101, 21, 2000)).toBe(false);
    expect(secondPress(last, 160, 21, 2100)).toBe(false);
  });
});
