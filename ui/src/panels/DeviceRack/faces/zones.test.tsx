import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfo } from "../../../api/types";
import { DeviceFace, faceFor } from "./index";
import {
  SAMPLER_ZONES,
  SFZ_REGIONS,
  dropRange,
  dragZoneEdge,
  dropZoneCommands,
  editOpcodeCommand,
  editZoneCommand,
  formatSamplerZone,
  formatSfzRegion,
  parseOpcodes,
  parseSamplerZone,
  parseSfzKey,
  parseSfzRegion,
  zonesOf,
  type Zone,
} from "./zones";

const zone = (over: Partial<Zone> = {}): Zone => ({ key: "zone.a", lo: 48, hi: 59, velLo: 0, velHi: 127, root: 52, tune: 0, volume: 0, pan: 0, sample: "/s/a.wav", ...over });

describe("sampler zones", () => {
  it("round-trips the zone format, paths with spaces included", () => {
    for (const v of ["60 55 66 /s/C4 soft.wav", "40 36 47 1 63 tune=-0.5 gain=-3 pan=0.25 /lib/E2 p.wav", "36 36 36 factory:piano"]) {
      expect(formatSamplerZone(parseSamplerZone("zone.x", v)!)).toBe(v);
    }
    const z = parseSamplerZone("zone.x", "40 36 47 1 63 tune=-0.5 gain=-3 pan=0.25 /lib/E2 p.wav")!;
    expect(z).toMatchObject({ root: 40, lo: 36, hi: 47, velLo: 1, velHi: 63, tune: -0.5, volume: -3, pan: 0.25, sample: "/lib/E2 p.wav" });
    expect(parseSamplerZone("zone.x", "60 55 /s/a.wav")).toBeNull();
    expect(parseSamplerZone("zone.x", "60 55 66")).toBeNull();
  });

  it("an edit is one set_device_data with its ranges in order", () => {
    const cmd = editZoneCommand(3, SAMPLER_ZONES, "", zone({ lo: 70, hi: 60, velLo: 100, velHi: 20 }));
    expect(cmd).toEqual({ type: "set_device_data", device: 3, key: "zone.a", value: "52 60 70 20 100 /s/a.wav" });
  });
});

describe("SFZ regions", () => {
  it("reads opcodes like the studio does: sample paths keep their spaces", () => {
    expect(parseOpcodes("sample=/a b/c d.wav lokey=c4 hikey=72 loop_mode=loop_continuous")).toEqual([
      ["sample", "/a b/c d.wav"],
      ["lokey", "c4"],
      ["hikey", "72"],
      ["loop_mode", "loop_continuous"],
    ]);
    expect(parseSfzKey("c4")).toBe(60);
    expect(parseSfzKey("c#4")).toBe(61);
    expect(parseSfzKey("db4")).toBe(61);
    expect(parseSfzKey("c-1")).toBe(0);
    expect(parseSfzKey("128")).toBeUndefined();
  });

  it("reads key, ranges, root, tune, volume and pan", () => {
    const z = parseSfzRegion("region.x", "sample=/x.wav key=40 lovel=10 hivel=90 transpose=2 tune=-50 volume=-6 pan=-50")!;
    expect(z).toMatchObject({ lo: 40, hi: 40, root: 40, velLo: 10, velHi: 90, tune: 1.5, volume: -6, pan: -0.5, sample: "/x.wav" });
  });

  it("round-trips an edit, keeping the opcodes the editor does not know", () => {
    const old = "sample=/lib/A0 soft.wav lokey=36 hikey=48 pitch_keycenter=40 loop_mode=loop_sustain ampeg_release=0.4";
    const z = parseSfzRegion("region.x", old)!;
    expect(formatSfzRegion(z, old)).toBe(old);
    const edited = formatSfzRegion({ ...z, hi: 50, tune: -1.25, pan: 0.3 }, old);
    expect(edited).toBe("sample=/lib/A0 soft.wav lokey=36 hikey=50 pitch_keycenter=40 loop_mode=loop_sustain ampeg_release=0.4 transpose=-1 tune=-25 pan=30");
    expect(parseSfzRegion("region.x", edited)).toMatchObject({ hi: 50, tune: -1.25, pan: 0.3 });
    // `key=` becomes explicit ranges and a root.
    expect(formatSfzRegion(parseSfzRegion("region.k", "sample=k.wav key=36")!, "sample=k.wav key=36")).toBe("sample=k.wav lokey=36 hikey=36 pitch_keycenter=36");
  });

  it("loop and trigger edits rewrite their opcodes only", () => {
    const old = "sample=/x.wav lokey=1 hikey=2 loopmode=one_shot";
    expect(editOpcodeCommand(5, "region.x", old, { loop_mode: "loop_continuous", loopmode: undefined, loop_start: "100" }).value).toBe(
      "sample=/x.wav lokey=1 hikey=2 loop_mode=loop_continuous loop_start=100",
    );
  });
});

describe("zone drops", () => {
  const data = { "zone.lo": "40 36 44 /s/lo.wav", "zone.hi": "72 70 80 /s/hi.wav", sample: "/s/one.wav" };

  it("lists zones from their prefix only", () => {
    expect(zonesOf(SAMPLER_ZONES, data).map((z) => z.key)).toEqual(["zone.lo", "zone.hi"]);
    expect(zonesOf(SFZ_REGIONS, { "region.a": "sample=/a.wav key=60", "region.bad": "lokey=1" }).map((z) => z.key)).toEqual(["region.a"]);
  });

  it("takes the key, or fills half-way to the neighbours", () => {
    const zones = zonesOf(SAMPLER_ZONES, data);
    expect(dropRange(60, zones, false)).toEqual([60, 60]);
    expect(dropRange(60, zones, true)).toEqual([53, 64]);
    expect(dropRange(10, zones, true)).toEqual([0, 22]);
    expect(dropRange(40, zones, true)).toEqual([40, 40]);
  });

  it("a dragged edge moves alone, and stops at the opposite one and at the ends", () => {
    const z = zonesOf(SAMPLER_ZONES, { "zone.a": "64 60 70 20 100 /s/a.wav" })[0];
    expect(dragZoneEdge(z, "lo", -3)).toMatchObject({ lo: 0, hi: 70, root: 64 });
    expect(dragZoneEdge(z, "lo", 90).lo).toBe(70);
    expect(dragZoneEdge(z, "hi", 200).hi).toBe(127);
    expect(dragZoneEdge(z, "velHi", 5).velHi).toBe(20);
    expect(dragZoneEdge(z, "velLo", 50)).toMatchObject({ velLo: 50, velHi: 100 });
  });

  it("one new zone per sample, named after it, on consecutive keys", () => {
    const cmds = dropZoneCommands(9, SAMPLER_ZONES, data, 60, ["/k/Lo.wav", "/s/lo.wav"], false);
    expect(cmds).toEqual([
      { type: "set_device_data", device: 9, key: "zone.lo_2", value: "60 60 60 /k/Lo.wav" },
      { type: "set_device_data", device: 9, key: "zone.lo_3", value: "61 61 61 /s/lo.wav" },
    ]);
    expect(dropZoneCommands(9, SFZ_REGIONS, {}, 36, ["/k/kick.wav"], false)[0]).toEqual({
      type: "set_device_data", device: 9, key: "region.kick", value: "sample=/k/kick.wav lokey=36 hikey=36 pitch_keycenter=36",
    });
  });
});

describe("zone face", () => {
  const info: DeviceInfo = { kind: "synth.sampler", name: "Sampler", role: "instrument", category: "", description: "", params: [
    { id: "gain", name: "Gain", group: "", min: -48, max: 12, default: -6, unit: "db", choices: [] },
  ] };
  it("the samplers get the zone map", () => {
    expect(faceFor(info)?.face).toBe("zones");
    expect(faceFor({ ...info, kind: "synth.multisampler" })?.face).toBe("zones");
    const html = renderToStaticMarkup(
      <DeviceFace device={{ id: 1, kind: info.kind, name: "S", params: {}, data: { "zone.a": "60 55 66 /s/a.wav", "zone.b": "70 67 80 /s/b.wav" } } as never} info={info} value={(p) => p.default} set={() => {}} setMany={() => {}} />,
    );
    expect(html.match(/class="fx-zone( is-selected)?"/g)).toHaveLength(2);
    expect(html).toContain("2 zones");
  });
});
