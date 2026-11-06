import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "./api/client";
import { SEEK_LOG_MS, useStudio, withDeviceNames } from "./store";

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

describe("taste events", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("logs a burst of seeks once, where it landed", async () => {
    vi.useFakeTimers();
    const event = vi.spyOn(api, "event").mockResolvedValue(null);
    vi.spyOn(api, "transport").mockResolvedValue(null as never);
    for (const b of [4, 8, 12]) void useStudio.getState().seek(b);
    expect(event).not.toHaveBeenCalled();
    vi.advanceTimersByTime(SEEK_LOG_MS);
    expect(event.mock.calls).toEqual([["seek", { beats: 12 }]]);
  });

  it("logs the metronome switch, and play is left to the studio", () => {
    const event = vi.spyOn(api, "event").mockResolvedValue(null);
    vi.spyOn(api, "transport").mockResolvedValue(null as never);
    const was = useStudio.getState().ui.metronome;
    useStudio.getState().toggleMetronome();
    expect(useStudio.getState().ui.metronome).toBe(!was);
    void useStudio.getState().play();
    expect(event.mock.calls).toEqual([["metronome", { enabled: !was }]]);
  });
});
