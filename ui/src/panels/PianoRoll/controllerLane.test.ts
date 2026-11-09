import { describe, expect, it } from "vitest";
import type { Clip, Controller } from "../../api/types";
import * as cl from "./controllerLane";

const bend: Controller = { type: "pitch_bend" };
const mod: Controller = { type: "cc", number: 1 };
const pt = (beat: number, value: number) => ({ beat, value });
const box = { top: 0, height: 110 };

describe("controller keys and the picker", () => {
  it("round-trips keys and refuses bad ones", () => {
    for (const c of [bend, mod, { type: "aftertouch" } as Controller, { type: "cc", number: 127 } as Controller]) {
      expect(cl.parseControllerKey(cl.controllerKey(c))).toEqual(c);
    }
    expect(cl.parseControllerKey("velocity")).toBeNull();
    expect(cl.parseControllerKey("cc:128")).toBeNull();
  });

  it("lists velocity, the common lanes, other used CCs, and marks lanes with data", () => {
    const clip = {
      controllers: [
        { controller: bend, points: [pt(0, 0.5)] },
        { controller: { type: "cc", number: 20 }, points: [pt(0, 0.1)] },
      ],
    } as unknown as Clip;
    const opts = cl.laneOptions(clip, "velocity");
    expect(opts[0].value).toBe("velocity");
    expect(opts.map((o) => o.value)).toEqual(["velocity", "pitch_bend", "cc:1", "aftertouch", "cc:11", "cc:74", "cc:64", "cc:20", "cc?"]);
    expect(opts.find((o) => o.value === "pitch_bend")).toMatchObject({ used: true, label: "● Pitch bend" });
    expect(opts.find((o) => o.value === "cc:1")).toMatchObject({ used: false, label: "Mod wheel (CC1)" });
    // A chosen custom CC without data is still listed.
    expect(cl.laneOptions(undefined, "cc:99").some((o) => o.value === "cc:99")).toBe(true);
  });
});

describe("value and y", () => {
  it("maps pitch bend bipolar around the centre and snaps near it to 0", () => {
    const top = cl.valueToY(1, bend, box);
    const mid = cl.valueToY(0, bend, box);
    const bottom = cl.valueToY(-1, bend, box);
    expect(top).toBe(cl.LANE_PAD);
    expect(bottom).toBe(box.height - cl.LANE_PAD);
    expect(mid).toBe(box.height / 2);
    expect(cl.yToValue(mid + 1, bend, box)).toBe(0);
    expect(cl.yToValue(top, bend, box)).toBe(1);
    expect(cl.yToValue(-50, bend, box)).toBe(1);
    expect(cl.yToValue(500, mod, box)).toBe(0);
    expect(cl.yToValue(cl.valueToY(0.25, mod, box), mod, box)).toBeCloseTo(0.25, 3);
  });
});

describe("the curve", () => {
  it("interpolates like the studio, with steps", () => {
    const ps = [pt(0, 0), pt(2, 1), pt(2, 0.2)];
    expect(cl.valueAt(ps, -1)).toBe(0);
    expect(cl.valueAt(ps, 1)).toBe(0.5);
    expect(cl.valueAt(ps, 2)).toBe(0.2);
    expect(cl.valueAt(ps, 9)).toBe(0.2);
    expect(cl.valueAt([], 1)).toBeNull();
  });

  it("replaces a span and holds the old curve at its edges", () => {
    const ps = [pt(0, 0), pt(4, 1)];
    const out = cl.replaceSpan(ps, 1, 3, cl.linePoints(1, 1, 3, 0));
    expect(out).toEqual([pt(0, 0), pt(1, 0.25), pt(1, 1), pt(3, 0), pt(3, 0.75), pt(4, 1)]);
    // Over the whole lane, nothing is kept.
    expect(cl.replaceSpan(ps, 0, 4, [pt(0, 0.5)])).toEqual([pt(0, 0.5)]);
    // Drawn right to left is the same span.
    expect(cl.replaceSpan(ps, 3, 1, [])).toEqual(cl.replaceSpan(ps, 1, 3, []));
  });

  it("thins a freehand stroke to its steps and corners", () => {
    // A ramp up then flat, sampled finely and drawn left to right.
    const samples = Array.from({ length: 81 }, (_, i) => pt(i / 20, Math.min(1, i / 40)));
    const ps = cl.strokePoints(samples, 0.25);
    expect(ps).toEqual([pt(0, 0), pt(2, 1), pt(4, 1)]);
    for (const p of ps) expect((p.beat / 0.25) % 1).toBe(0);
    // Drawing back over a span replaces the first pass.
    expect(cl.strokePoints([pt(0, 0.2), pt(2, 0.2), pt(0, 0.8)], 0.25)).toEqual([pt(0, 0.8), pt(2, 0.2)]);
    // A click is one point on its nearest step.
    expect(cl.strokePoints([pt(1.1, 0.4)], 0.25)).toEqual([pt(1, 0.4)]);
  });

  it("makes curves that start and end on the drag and bend as asked", () => {
    for (const shape of ["exp", "s"] as const) {
      for (const bendBy of [-6, 3, 8]) {
        expect(cl.shapeAt(0, shape, bendBy)).toBeCloseTo(0, 9);
        expect(cl.shapeAt(1, shape, bendBy)).toBeCloseTo(1, 9);
        // Monotone.
        let last = -1;
        for (let t = 0; t <= 1.0001; t += 0.05) {
          const y = cl.shapeAt(t, shape, bendBy);
          expect(y).toBeGreaterThanOrEqual(last - 1e-9);
          last = y;
        }
      }
    }
    expect(cl.shapeAt(0.5, "exp", 3)).toBeLessThan(0.5);
    expect(cl.shapeAt(0.5, "exp", -3)).toBeGreaterThan(0.5);
    expect(cl.shapeAt(0.25, "s", 6)).toBeLessThan(0.25);
    expect(cl.shapeAt(0.25, "s", -6)).toBeGreaterThan(0.25);
    expect(cl.shapeAt(0.3, "exp", 0)).toBe(0.3);

    const c = cl.curvePoints(0, -1, 4, 1, "exp", 4, 0.125);
    expect(c[0]).toEqual(pt(0, -1));
    expect(c[c.length - 1]).toEqual(pt(4, 1));
    expect(c.length).toBeGreaterThan(4);
    for (const p of c) expect(p.value).toBeGreaterThanOrEqual(-1);
    // No bend is a straight line: two points.
    expect(cl.curvePoints(0, 0, 4, 1, "s", 0, 0.125)).toEqual([pt(0, 0), pt(4, 1)]);
  });
});

describe("point edits", () => {
  const at: cl.ToScreen = (p) => ({ x: p.beat * 10, y: 100 - p.value * 100 });

  it("adds after points on the same beat, removes and moves", () => {
    const ps = [pt(0, 0), pt(2, 1)];
    expect(cl.addPoint(ps, pt(1, 0.5))).toEqual({ points: [pt(0, 0), pt(1, 0.5), pt(2, 1)], index: 1 });
    expect(cl.addPoint(ps, pt(2, 0.3)).index).toBe(2);
    expect(cl.removePoints(ps, new Set([0]))).toEqual([pt(2, 1)]);

    // Moving a point past another re-sorts and keeps it selected; the group stays in range.
    const m = cl.movePoints([pt(0, 0.5), pt(1, 0.5), pt(2, 0.5)], new Set([0]), 1.5, 0.9, mod);
    expect(m.points).toEqual([pt(1, 0.5), pt(1.5, 1), pt(2, 0.5)]);
    expect([...m.selected]).toEqual([1]);
    const left = cl.movePoints([pt(1, 0), pt(2, 0)], new Set([0, 1]), -5, -1, bend);
    expect(left.points).toEqual([pt(0, -1), pt(1, -1)]);
  });

  it("hits the nearest point and selects by marquee", () => {
    const ps = [pt(0, 0), pt(1, 0.5), pt(1.2, 0.5)];
    expect(cl.hitPoint(ps, 10.5, 51, at)).toBe(1);
    expect(cl.hitPoint(ps, 50, 50, at)).toBe(-1);
    expect([...cl.pointsInRect(ps, { x0: 15, y0: 0, x1: 5, y1: 60 }, at)]).toEqual([1, 2]);
  });

  it("builds the one command that sets the lane", () => {
    expect(cl.setLaneCommand(7, bend, [pt(0, 1)])).toEqual({ type: "set_controller_lane", clip: 7, controller: bend, points: [pt(0, 1)] });
    expect(cl.samePoints([pt(0, 1)], [pt(0, 1)])).toBe(true);
    expect(cl.samePoints([pt(0, 1)], [])).toBe(false);
  });
});
