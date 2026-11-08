import { describe, expect, it } from "vitest";
import type { AutomationLane, DeviceInfo, Track } from "../../api/types";
import {
  describeTarget,
  displayRows,
  formatValue,
  dragCurve,
  hitPoint,
  segmentAt,
  laneTargets,
  movePoint,
  valueAt,
  valueToY,
  yToValue,
} from "./automation";
import { trackRows } from "./groups";

const synth: DeviceInfo = {
  kind: "synth.basic",
  name: "Basic",
  role: "instrument",
  category: "Analog",
  description: "",
  params: [{ id: "cutoff", name: "Cutoff", min: 20, max: 20000, default: 2000, unit: "hz", choices: [], group: "" }],
};
const track = (id: number): Track => ({
  id,
  name: `T${id}`,
  kind: "instrument",
  color: "#888888",
  instrument: { id: 10 + id, kind: "synth.basic", name: "Basic", params: { cutoff: 800 }, data: {}, bypass: false } as unknown as Track["instrument"],
  bus: { volume_db: -6, pan: 0, effects: [] },
  mute: false,
  solo: false,
  armed: false,
});
const tracks = [track(1), track(2)];
const lane = (id: number, target: AutomationLane["target"]): AutomationLane => ({ id, target, points: [], enabled: true });

describe("automation lanes", () => {
  it("offers a track's fader, pan and its devices' params", () => {
    const t = laneTargets(tracks[0], [synth]);
    expect(t.map((x) => x.label)).toEqual(["Volume", "Pan", "Basic: Cutoff"]);
    expect(t[0].range.value).toBe(-6);
    expect(t[2].range).toMatchObject({ min: 20, max: 20000, value: 800 });
    const project = { tracks, master: { volume_db: 0, pan: 0, effects: [] } };
    expect(describeTarget(project, [synth], { type: "device_param", device: 12, param: "cutoff" }).label).toBe("Basic: Cutoff");
  });

  it("maps values to height and back", () => {
    const r = { min: -1, max: 1, value: 0, unit: "pan" };
    expect(valueToY(1, r, 100, 58)).toBe(104);
    expect(valueToY(-1, r, 100, 58)).toBe(154);
    expect(yToValue(129, r, 100, 58)).toBeCloseTo(0);
    expect(yToValue(0, r, 100, 58)).toBe(1);
    expect(formatValue(-0.5, r)).toBe("50L");
    // Hz on a log scale: 632 Hz (the geometric middle of 20..20000) sits halfway.
    const hz = { min: 20, max: 20000, value: 1000, unit: "hz" };
    expect(valueToY(Math.sqrt(20 * 20000), hz, 0, 108)).toBeCloseTo(54);
    expect(yToValue(54, hz, 0, 108)).toBeCloseTo(Math.sqrt(20 * 20000));
  });

  it("plays like the engine: holds, straight and curved segments, steps", () => {
    const pts = [
      { beat: 0, value: 0 },
      { beat: 4, value: 1, curve: 1 },
      { beat: 8, value: 0 },
      { beat: 8, value: 1 },
    ];
    expect(valueAt([], 3, 0.25)).toBe(0.25);
    expect(valueAt(pts, -1, 9)).toBe(0);
    expect(valueAt(pts, 2, 9)).toBeCloseTo(0.5);
    // curve 1: t^4 -> slow start
    expect(valueAt(pts, 6, 9)).toBeCloseTo(1 - 0.5 ** 4);
    expect(valueAt(pts, 8, 9)).toBe(1);
    expect(valueAt(pts, 20, 9)).toBe(1);
  });

  it("hits and moves points without reordering them", () => {
    const pts = [
      { beat: 0, value: 0 },
      { beat: 4, value: 1 },
      { beat: 8, value: 0 },
    ];
    expect(hitPoint(pts, 41, 0, (b) => b * 10, (v) => v * 0)).toBe(1);
    expect(hitPoint(pts, 60, 0, (b) => b * 10, () => 0)).toBe(-1);
    expect(movePoint(pts, 1, 12, 0.5)[1]).toEqual({ beat: 8, value: 0.5 });
  });

  it("shows open tracks' lanes under them, then an add row", () => {
    const project = {
      tracks,
      automation: [lane(5, { type: "track_pan", track: 2 }), lane(6, { type: "device_param", device: 12, param: "cutoff" })],
    };
    const rows = displayRows(trackRows(tracks), project, new Set([2]));
    expect(rows.map((r) => `${r.kind}:${r.track.id}${r.kind === "lane" ? `:${r.lane.id}` : ""}`)).toEqual([
      "track:1",
      "track:2",
      "lane:2:5",
      "lane:2:6",
      "add:2",
    ]);
    expect(displayRows(trackRows(tracks), project, new Set()).length).toBe(2);
  });

  it("finds segments and bends them with a drag", () => {
    const pts = [
      { beat: 0, value: 0 },
      { beat: 4, value: 1 },
    ];
    expect(segmentAt(pts, 2)).toBe(0);
    expect(segmentAt(pts, 5)).toBe(-1);
    expect(dragCurve(0, 40, true)).toBe(0.5);
    expect(dragCurve(0, 40, false)).toBe(-0.5);
    expect(dragCurve(0.9, 400, true)).toBe(1);
  });
});
