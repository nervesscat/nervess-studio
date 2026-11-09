import { describe, expect, it } from "vitest";
import type { AutomationTarget } from "../api/types";
import { Pass, PASS_THIN, startPass } from "./recorder";

const vol: AutomationTarget = { type: "track_volume", track: 1 };

describe("recorded passes", () => {
  it("touch writes from the first move to the release", () => {
    const p = new Pass(vol, "touch", 0);
    p.move(4, -6);
    p.move(4.5, -9);
    p.move(4.2, -1); // a beat that went back (a loop) is ignored
    p.move(5, -12);
    expect(p.finish(5.25)).toEqual({
      type: "write_automation",
      target: vol,
      from: 4,
      to: 5.25,
      points: [{ beat: 4, value: -6 }, { beat: 4.5, value: -9 }, { beat: 5, value: -12 }],
      thin: PASS_THIN,
    });
  });

  it("latch holds the last value until the stop; write starts where playback did", () => {
    const l = new Pass(vol, "latch", 0);
    l.move(2, -3);
    expect(l.finish(8)).toMatchObject({ from: 2, to: 8, points: [{ beat: 2, value: -3 }, { beat: 8, value: -3 }] });
    const w = new Pass(vol, "write", 1);
    w.move(3, -6);
    expect(w.finish(6)).toMatchObject({ from: 1, to: 6, points: [{ beat: 1, value: -6 }, { beat: 3, value: -6 }, { beat: 6, value: -6 }] });
  });

  it("only touch, latch and write record, and only while playing; an untouched pass writes nothing", () => {
    expect(startPass("read", true, vol, 0)).toBeNull();
    expect(startPass("trim", true, vol, 0)).toBeNull();
    expect(startPass("touch", false, vol, 0)).toBeNull();
    expect(startPass("latch", true, vol, 0)?.endsOnRelease).toBe(false);
    expect(new Pass(vol, "touch", 0).finish(3)).toBeNull();
  });
});
