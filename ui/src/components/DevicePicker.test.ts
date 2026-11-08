import { describe, expect, it } from "vitest";
import type { DeviceInfo } from "../api/types";
import { filterDevices } from "./DevicePicker";

const d = (kind: string, name: string, category: string, role: DeviceInfo["role"] = "effect") =>
  ({ kind, name, category, role, description: `${name} effect`, params: [] }) as DeviceInfo;

describe("device picker", () => {
  it("filters by role and text, grouped by category", () => {
    const all = [d("fx.delay", "Delay", "Time"), d("fx.comp", "Compressor", "Dynamics"), d("fx.chorus", "Chorus", "Time"), d("synth.poly", "Poly", "Synth", "instrument")];
    expect(filterDevices(all, "effect", "").map(([c, ds]) => [c, ds.map((x) => x.name)])).toEqual([
      ["Dynamics", ["Compressor"]],
      ["Time", ["Chorus", "Delay"]],
    ]);
    expect(filterDevices(all, "effect", "del").map(([, ds]) => ds[0].kind)).toEqual(["fx.delay"]);
    expect(filterDevices(all, "instrument", "poly")).toHaveLength(1);
  });
});
