import { describe, expect, it } from "vitest";
import { useStudio, withDeviceNames } from "./store";

describe("store", () => {
  it("keeps the selection", () => {
    useStudio.getState().select({ selectedTrack: 3 });
    expect(useStudio.getState().selectedTrack).toBe(3);
  });
});

describe("withDeviceNames", () => {
  const devices = [
    { kind: "synth.poly", name: "Poly" },
    { kind: "fx.delay", name: "Delay" },
  ];
  it("names new instruments and effects after their device", () => {
    const out = withDeviceNames(
      [
        { type: "set_instrument", track: 1, kind: "synth.poly", name: null },
        { type: "add_effect", track: null, kind: "fx.delay", name: null, index: null },
      ],
      devices,
    );
    expect(out.map((c) => c.name)).toEqual(["Poly", "Delay"]);
  });
  it("keeps given names, unknown kinds and other commands as they are", () => {
    const cmds = [
      { type: "set_instrument", track: 1, kind: "synth.poly", name: "Lead" },
      { type: "add_effect", track: 1, kind: "fx.unknown", name: null, index: null },
      { type: "add_track", name: "", kind: "instrument", color: null, index: null },
    ];
    expect(withDeviceNames(cmds, devices)).toEqual([cmds[0], { ...cmds[1], name: null }, cmds[2]]);
  });
});
