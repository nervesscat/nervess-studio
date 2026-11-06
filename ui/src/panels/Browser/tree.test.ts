import { describe, expect, it } from "vitest";
import type { DeviceInfoWithPresets } from "../../api/types";
import { buildRows, parentRow, stepRow } from "./tree";

const dev = (kind: string, name: string, role: "instrument" | "effect", category: string, presets: string[] = []): DeviceInfoWithPresets => ({
  kind,
  name,
  role,
  category,
  description: `${name} description`,
  params: [],
  presets: presets.map((p) => ({ name: p, tags: p === "Glass Pad" ? ["pad"] : [], params: [] })),
});

const devices = [
  dev("synth.poly", "Poly", "instrument", "Analog", ["Glass Pad", "Brass"]),
  dev("synth.chip", "Chip", "instrument", "Chip", ["Square Lead"]),
  dev("fx.delay", "Delay", "effect", "Delay"),
];

describe("browser tree", () => {
  it("groups by role and category with devices closed", () => {
    const rows = buildRows(devices, "", new Set());
    expect(rows.map((r) => r.key)).toEqual([
      "sec:instrument",
      "cat:instrument:Analog",
      "dev:synth.poly",
      "cat:instrument:Chip",
      "dev:synth.chip",
      "sec:effect",
      "cat:effect:Delay",
      "dev:fx.delay",
    ]);
    expect(rows[0].count).toBe(2);
  });
  it("opens a device's presets and folds a category", () => {
    const rows = buildRows(devices, "", new Set(["dev:synth.poly", "cat:instrument:Chip"]));
    expect(rows.filter((r) => r.type === "preset").map((r) => r.label)).toEqual(["Glass Pad", "Brass"]);
    expect(rows.some((r) => r.key === "dev:synth.chip")).toBe(false);
  });
  it("searches names, categories and presets", () => {
    const pad = buildRows(devices, "pad", new Set());
    expect(pad.filter((r) => r.type !== "section" && r.type !== "category").map((r) => r.label)).toEqual(["Poly", "Glass Pad"]);
    expect(buildRows(devices, "poly brass", new Set()).filter((r) => r.type === "preset").map((r) => r.label)).toEqual(["Brass"]);
    expect(buildRows(devices, "delay", new Set()).map((r) => r.key)).toEqual(["sec:effect", "cat:effect:Delay", "dev:fx.delay"]);
    expect(buildRows(devices, "zzz", new Set())).toEqual([]);
  });
  it("steps through rows and finds parents", () => {
    const rows = buildRows(devices, "", new Set());
    expect(stepRow(rows, "dev:synth.poly", 1)?.key).toBe("cat:instrument:Chip");
    expect(stepRow(rows, "dev:fx.delay", 5)?.key).toBe("dev:fx.delay");
    expect(stepRow(rows, null, 1)?.key).toBe("sec:instrument");
    expect(parentRow(rows, rows[2])?.key).toBe("cat:instrument:Analog");
  });
});
