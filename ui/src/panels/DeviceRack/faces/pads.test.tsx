import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { DeviceInfo, ParamInfo } from "../../../api/types";
import { pathsFromText } from "./drop";
import { DeviceFace } from "./index";
import { baseName, chokeLabel, dropCommands, fileName, isFolderPath, mpcOrder, padGlobals, padSource, samplerPads } from "./pads";

const p = (id: string, name: string, group: string, extra: Partial<ParamInfo> = {}): ParamInfo => ({
  id, name, group, min: 0, max: 1, default: 0, unit: "normal", choices: [], ...extra,
});
const SOUNDS = ["Kick", "Snare", "Clap"];
const pad = (n: number) => [
  p(`p${n}_sound`, "Sound", `Pad ${n}`, { unit: "choice", choices: SOUNDS, max: 2, default: (n - 1) % 3 }),
  p(`p${n}_tune`, "Tune", `Pad ${n}`, { min: -24, max: 24, unit: "semitones" }),
  p(`p${n}_level`, "Level", `Pad ${n}`, { min: -48, max: 12, unit: "db" }),
  p(`p${n}_choke`, "Choke", `Pad ${n}`, { unit: "choice", choices: ["None", "1", "2"], max: 2 }),
];
const params = [...Array.from({ length: 16 }, (_, i) => pad(i + 1)).flat(), p("tune", "Tune", "Kit"), p("gain", "Gain", "")];
const info: DeviceInfo = { kind: "synth.drumsampler", name: "Drum Sampler", role: "instrument", category: "Drums", description: "", params };

describe("pad editor model", () => {
  it("finds 16 pads by their groups, notes 36..51, sound and choke params", () => {
    const pads = samplerPads(params);
    expect(pads.map((x) => x.n)).toEqual(Array.from({ length: 16 }, (_, i) => i + 1));
    expect(pads[0].note).toBe(36);
    expect(pads[15].note).toBe(51);
    expect(pads[2].sound?.id).toBe("p3_sound");
    expect(pads[2].choke?.id).toBe("p3_choke");
    expect(pads[2].params).toHaveLength(4);
    expect(padGlobals(params).map((x) => x.id)).toEqual(["tune", "gain"]);
  });

  it("lays pads out MPC style: 13..16 on top, 1..4 at the bottom", () => {
    const order = mpcOrder(samplerPads(params)).map((x) => x.n);
    expect(order.slice(0, 4)).toEqual([13, 14, 15, 16]);
    expect(order.slice(12)).toEqual([1, 2, 3, 4]);
  });

  it("names a pad by its sample, a factory drum, the kit or its sound", () => {
    const [p1] = samplerPads(params);
    expect(padSource(p1, { "pad.1": "/kits/808/Kick Long.wav" }, 0)).toEqual({ label: "Kick Long", from: "sample" });
    expect(padSource(p1, { "pad.1": "factory:Clap" }, 0)).toEqual({ label: "Clap", from: "factory" });
    expect(padSource(p1, { kit: "/kits/909" }, 1)).toEqual({ label: "Snare", from: "kit" });
    expect(padSource(p1, { "pad.1": "" }, 2)).toEqual({ label: "Clap", from: "sound" });
    expect(chokeLabel(p1, 2)).toBe("2");
    expect(baseName("C:\\kits\\hat.flac")).toBe("hat");
    expect(baseName("/kits/909/")).toBe("909");
    expect(fileName("C:\\kits\\hat.flac")).toBe("hat.flac");
  });

  it("a file drop sets pad.<n>, several fill the pads after it, a folder sets the kit", () => {
    const dev = { id: 7 };
    expect(dropCommands(dev, 3, ["/a/kick.wav"])).toEqual([{ type: "set_device_data", device: 7, key: "pad.3", value: "/a/kick.wav" }]);
    expect(dropCommands(dev, 15, ["/a/1.wav", "/a/2.wav", "/a/3.wav"]).map((c) => c.key)).toEqual(["pad.15", "pad.16"]);
    expect(dropCommands(dev, 1, ["/kits/909"])).toEqual([{ type: "set_device_data", device: 7, key: "kit", value: "/kits/909" }]);
    expect(isFolderPath("factory:Kick")).toBe(false);
    expect(isFolderPath("/kits/909/")).toBe(true);
  });

  it("reads dropped paths from text and file URLs", () => {
    expect(pathsFromText("file:///home/me/My%20Kick.wav\r\n# comment\nhttps://x.y/z.wav\n/abs/snare.wav")).toEqual(["/home/me/My Kick.wav", "/abs/snare.wav"]);
    expect(pathsFromText("file:///C:/kits/hat.wav")).toEqual(["C:/kits/hat.wav"]);
  });

  it("the drum sampler's face is the pad grid with the selected pad's knobs", () => {
    const html = renderToStaticMarkup(
      <DeviceFace
        device={{ id: 1, kind: info.kind, name: info.name, params: {}, data: { "pad.2": "/s/Snare 1.wav" }, enabled: true } as never}
        info={info}
        value={(q) => q.default}
        set={() => {}}
        setMany={() => {}}
      />,
    );
    expect(html.match(/class="fx-pad /g)).toHaveLength(16);
    expect(html).toContain("Snare 1");
    expect(html).toContain("C2");
    expect(html.match(/class="fx-pad-clear"/g)).toHaveLength(1);
    expect(html).toContain(">Steps<");
  });
});
