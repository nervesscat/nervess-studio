import { describe, expect, it } from "vitest";
import type { AutomationCommand, AutomationLane, Device, DeviceInfo, Project } from "../api/types";
import { addSample, isLive, liveValue, paramLaneTarget, writable, writeCommand, type Sample } from "./live";

const info: DeviceInfo = {
  kind: "synth.x", name: "X", role: "instrument", category: "", description: "",
  params: [
    { id: "cutoff", name: "Cutoff", group: "Filter", min: 0, max: 1, default: 0.5, unit: "normal", choices: [] },
    { id: "on", name: "On", group: "", min: 0, max: 1, default: 1, unit: "toggle", choices: [] },
  ],
};
const device = { id: 3, kind: "synth.x", name: "X", params: { cutoff: 0.25 }, data: {}, bypass: false } as unknown as Device;
const lane = (enabled = true): AutomationLane => ({
  id: 9, enabled, target: { type: "device_param", device: 3, param: "cutoff" }, points: [{ beat: 0, value: 0 }, { beat: 4, value: 1 }],
});
const project = (automation: AutomationLane[]) => ({ automation }) as unknown as Project;

describe("live automation", () => {
  it("shows the lane's value only while playing an enabled lane", () => {
    expect(liveValue(lane(), 2, 0.25, true)).toBeCloseTo(0.5);
    expect(liveValue(lane(), 2, 0.25, false)).toBe(0.25);
    expect(liveValue(lane(false), 2, 0.25, true)).toBe(0.25);
    expect(liveValue(null, 2, 0.25, true)).toBe(0.25);
    expect(isLive({ ...lane(), points: [] })).toBe(false);
  });

  it("records forward-only samples and ends the take when the loop wraps", () => {
    let s: Sample[] = [];
    for (const [beat, value] of [[1, 0.1], [1.5, 0.2], [1.5, 0.3], [2, 0.4], [0.5, 0.9]]) s = addSample(s, { beat, value });
    expect(s).toEqual([{ beat: 1, value: 0.1 }, { beat: 1.5, value: 0.3 }, { beat: 2, value: 0.4 }]);
  });

  it("writes a take as one command: a new lane, or over the span in the existing one", () => {
    const target = paramLaneTarget(device, info, info.params[0]);
    expect(target.current).toBe(0.25);
    expect(writable(info.params[0])).toBe(true);
    expect(writable(info.params[1])).toBe(false);
    const take = [{ beat: 1, value: 0.2 }, { beat: 2, value: 0.4 }, { beat: 3, value: 0.6 }];
    const fresh = writeCommand(project([]), target, take) as AutomationCommand;
    expect(fresh).toEqual({ type: "add_automation_lane", target: target.target, points: [{ beat: 1, value: 0.2 }, { beat: 3, value: 0.6 }] });
    const over = writeCommand(project([lane()]), target, take) as AutomationCommand;
    expect(over).toEqual({
      type: "set_automation_points", lane: 9,
      points: [{ beat: 0, value: 0 }, { beat: 1, value: 0.2 }, { beat: 3, value: 0.6 }, { beat: 4, value: 1 }],
    });
    expect(writeCommand(project([]), target, [])).toBeNull();
  });
});
