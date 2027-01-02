import { describe, expect, it } from "vitest";
import { dataFields } from "./dataFields";

describe("the texts a device keeps besides its knobs", () => {
  const drums = { kind: "synth.drummachine", data: { kit: "/k", "pattern.A": "1:x...", chain: "AAAB" } };
  it("leaves out what the face shows, and names the rest", () => {
    expect(dataFields(drums, "pads")).toEqual([{ key: "chain", label: "Pattern chain", value: "AAAB" }]);
    expect(dataFields(drums, null).map((f) => f.label)).toEqual(["Kit", "Pattern A", "Pattern chain"]);
    expect(dataFields({ kind: "synth.external", data: { port: "USB" } }, null)).toEqual([]);
  });
  it("keeps a plugin's own memory to itself", () => {
    expect(dataFields({ kind: "clap:acme", data: { plugin_state: "UwAA=", plugin_controller_state: "AA==" } }, null)).toEqual([]);
  });
  it("offers a SoundFont's sounds before one is picked", () => {
    expect(dataFields({ kind: "synth.multisampler", data: { sf2: "/a.sf2" } }, "zones").map((f) => f.label)).toEqual(["SoundFont", "Sound"]);
  });
});
