import { describe, expect, it } from "vitest";
import type { DeviceInfoWithPresets } from "../../api/types";
import { bestMatch, buildRows, parentRow, stepRow } from "./tree";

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

describe("what Enter in the search adds", () => {
  const fx = [dev("fx.hall", "Hall", "effect", "Reverb", ["Concert Hall"]), dev("fx.plate", "Plate Reverb", "effect", "Reverb", ["Bright Plate"])].map((d) =>
    d.kind === "fx.hall" ? { ...d, description: "A hall, bigger than a plate" } : d,
  );
  const best = (q: string) => bestMatch(buildRows(fx, q, new Set()), q)?.label;
  it("is the best name, not the first row", () => {
    expect(best("plate")).toBe("Plate Reverb");
    expect(best("bright pl")).toBe("Bright Plate");
    expect(best("bigger")).toBe("Hall");
    expect(best("zzz")).toBeUndefined();
  });

  it("is the preset that has the tags, not the device it belongs to", () => {
    const acid = { ...dev("synth.acid", "Acid", "instrument", "Analog"), presets: [{ name: "Rubber", tags: ["round", "bass"], params: {} }] };
    expect(bestMatch(buildRows([acid], "round bass", new Set()), "round bass")?.label).toBe("Rubber");
  });

  it("is the instrument's preset, not an effect's setting for that instrument", () => {
    const all = [dev("synth.dx", "DX", "instrument", "FM", ["Tine Piano"]), dev("fx.glue", "Glue", "effect", "Dynamics", ["Piano Smooth"])];
    expect(bestMatch(buildRows(all, "piano", new Set()), "piano")?.label).toBe("Tine Piano");
  });
});

describe("hosted plugins in the browser tree", () => {
  const plugin = (kind: string, name: string, role: "instrument" | "effect", vendor: string, format: "clap" | "vst3" | "lv2") => ({
    ...dev(kind, name, role, "Synth"),
    plugin: { format, vendor, version: "1.0" },
  });
  const all = [
    ...devices,
    plugin("clap:org.surge-synth-team.surge-xt", "Surge XT", "instrument", "Surge Synth Team", "clap"),
    plugin("lv2:http://calf.sourceforge.net/plugins/Reverb", "Calf Reverb", "effect", "Calf Studio Gear", "lv2"),
    plugin("vst3:0123", "Mystery", "effect", "", "vst3"),
  ];

  it("get their own sections, by vendor, with a format badge", () => {
    const rows = buildRows(all, "", new Set());
    const keys = rows.map((r) => r.key);
    expect(keys.slice(keys.indexOf("sec:plugin:instrument"))).toEqual([
      "sec:plugin:instrument",
      "cat:plugin:instrument:Surge Synth Team",
      "dev:clap:org.surge-synth-team.surge-xt",
      "sec:plugin:effect",
      "cat:plugin:effect:Calf Studio Gear",
      "dev:lv2:http://calf.sourceforge.net/plugins/Reverb",
      "cat:plugin:effect:Unknown vendor",
      "dev:vst3:0123",
    ]);
    expect(rows.find((r) => r.key === "dev:clap:org.surge-synth-team.surge-xt")?.badge).toBe("CLAP");
    expect(rows.find((r) => r.key === "dev:synth.poly")?.badge).toBeUndefined();
    expect(rows.find((r) => r.key === "sec:instrument")?.count).toBe(2);
  });

  it("are found by vendor and format", () => {
    expect(buildRows(all, "calf", new Set()).filter((r) => r.type === "device").map((r) => r.label)).toEqual(["Calf Reverb"]);
    expect(buildRows(all, "lv2", new Set()).filter((r) => r.type === "device").map((r) => r.label)).toEqual(["Calf Reverb"]);
  });
});
