import { describe, expect, it } from "vitest";
import type { DeviceInfo } from "../api/types";
import { firstCommand, presetParams } from "./devices";

describe("adding devices", () => {
  const inst = { kind: "synth.poly", role: "instrument" as const };
  const fx = { kind: "fx.delay", role: "effect" as const };
  it("picks the command for each target", () => {
    expect(firstCommand(inst, { track: 3 }, "instrument")).toMatchObject({ type: "set_instrument", track: 3 });
    expect(firstCommand(inst, { track: 3 }, "audio")).toBeNull();
    expect(firstCommand(inst, { newTrack: true })).toMatchObject({ type: "add_track", kind: "instrument" });
    expect(firstCommand(inst, { master: true })).toBeNull();
    expect(firstCommand(fx, { master: true })).toMatchObject({ type: "add_effect", track: null });
    expect(firstCommand(fx, { track: 3 }, "audio")).toMatchObject({ type: "add_effect", track: 3 });
  });
  it("fills a preset's missing params with defaults", () => {
    const info = {
      kind: "synth.poly",
      params: [
        { id: "a", default: 0.5 },
        { id: "b", default: 1 },
      ],
      presets: [{ name: "P", tags: [], params: [["a", 0.9]] }],
    } as unknown as DeviceInfo;
    expect(presetParams(info, "P")).toEqual({ a: 0.9, b: 1 });
    expect(presetParams(info, "nope")).toBeNull();
  });
});
