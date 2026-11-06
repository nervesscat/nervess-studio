import { describe, expect, it } from "vitest";
import { overviewLanes, ovBeat, ovX, scrollForDrag, scrollForPress, viewportBox } from "./overview";

const s = { width: 1000, beats: 200 };

describe("song overview", () => {
  it("maps the whole song onto the strip", () => {
    expect(ovX(100, s)).toBe(500);
    expect(ovBeat(250, s)).toBe(50);
  });

  it("boxes the visible part and keeps it on the strip", () => {
    // 20 px per beat, 400 px wide view from beat 10: beats 10..30 → x 50..150.
    expect(viewportBox(200, 400, 20, s)).toEqual({ x: 50, w: 100 });
    expect(viewportBox(200, 1, 20, s).w).toBe(6);
    expect(viewportBox(20_000, 400, 20, s).x).toBe(900);
  });

  it("grabs the box where pressed, or centres it on a press outside", () => {
    const box = { x: 50, w: 100 };
    expect(scrollForPress(80, box, s, 20)).toEqual({ scrollX: 200, grab: 30 });
    const out = scrollForPress(600, box, s, 20);
    expect(out.grab).toBe(50);
    expect(out.scrollX).toBe(ovBeat(550, s) * 20);
    expect(scrollForDrag(700, 30, s, 20)).toBe(ovBeat(670, s) * 20);
    expect(overviewLanes(30, 24)).toBe(12);
    expect(overviewLanes(0, 24)).toBe(1);
  });
});
