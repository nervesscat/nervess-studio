import { describe, expect, it } from "vitest";
import { transportNow, useStudio } from "./store";

describe("transport clock", () => {
  it("a position report while playing moves the clock, not the store", () => {
    const s = useStudio.getState();
    s.setTransport({ playing: true, position_beats: 4 });
    const before = useStudio.getState().transport;
    useStudio.getState().setTransport({ playing: true, position_beats: 5 });
    expect(useStudio.getState().transport).toBe(before);
    expect(transportNow().position_beats).toBe(5);
  });

  it("stop starts from the newest position, not the stored one", () => {
    const s = useStudio.getState();
    s.setTransport({ playing: true, position_beats: 8 });
    s.setTransport({ playing: true, position_beats: 9 });
    s.stop();
    expect(useStudio.getState().transport.playing).toBe(false);
    expect(useStudio.getState().transport.position_beats).toBe(9);
  });
});
