import { describe, expect, it } from "vitest";
import { editLine, lately, percent, segments, topDevices, type DeviceTaste, type EditFate } from "./taste";

describe("taste view helpers", () => {
  it("bar segments skip empty counts and add up to one", () => {
    const s = segments({ kept: 3, adjusted: 0, undone: 1 }, ["kept", "adjusted", "reverted", "undone"]);
    expect(s.map((x) => x.key)).toEqual(["kept", "undone"]);
    expect(s.reduce((a, x) => a + x.share, 0)).toBeCloseTo(1);
    expect(segments({}, ["kept"])).toEqual([]);
  });

  it("edits read as command and device name", () => {
    const e: EditFate = { seq: 4, at_ms: 0, agent: "claude", command_type: "set_param", commands: 3, about: "fx.delay", fate: "undone", decided_by: 9 };
    expect(editLine(e, new Map([["fx.delay", "Delay"]]))).toBe("Changed settings · Delay + 2 more");
    expect(editLine({ ...e, command_type: "add_midi_clip", about: "track 2", commands: 1 }, new Map())).toBe("Added MIDI clip");
    expect(editLine({ ...e, command_type: "remove_track", about: "project", commands: 1 }, new Map())).toBe("Removed track");
    // With the log's own line for the step at hand (describeStep), that.
    expect(editLine(e, new Map(), "Delay mix → 40% + 2 more")).toBe("Delay mix → 40% + 2 more");
  });

  it("devices: used ones only, in the profile's order; percentages clamp", () => {
    const d = (kind: string, added: number) => ({ kind, added }) as DeviceTaste;
    expect(topDevices([d("a", 2), d("b", 0), d("c", 1)]).map((x) => x.kind)).toEqual(["a", "c"]);
    expect(percent(0.456)).toBe("46%");
    expect(percent(2)).toBe("100%");
  });

  it("habits read where the human is lately", () => {
    const st = { count: 3, min: 90, max: 128, median: 92, mean: 103 };
    expect(lately({ ...st, recent: 127 })).toBe(127);
    expect(lately(st)).toBe(92);
  });
});
