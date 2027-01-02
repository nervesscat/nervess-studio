import { expect, it } from "vitest";
import { rollOf, wheelTurn } from "./wheel";

const wheel = (deltaX: number, deltaY: number, shiftKey = false) => wheelTurn({ deltaX, deltaY, shiftKey });

it("turns a control up and down, and leaves a sideways scroll to the panel", () => {
  expect(wheel(0, -100)).toBe(1);
  expect(wheel(0, 100)).toBe(-1);
  expect(wheel(3, -40)).toBe(1); // a finger is never quite straight
  expect(wheel(40, 0)).toBe(0);
  expect(wheel(-40, 6)).toBe(0);
});

it("reads the wheel with Shift held, which the browser turns sideways", () => {
  expect(wheel(-100, 0, true)).toBe(1);
  expect(wheel(100, 0, true)).toBe(-1);
  expect(wheel(0, -100, true)).toBe(1);
});

it("is one roll while the pointer stays and the turns follow each other, whatever comes under it", () => {
  const blank = {} as EventTarget;
  const knob = {} as EventTarget;
  const turn = (target: EventTarget, timeStamp: number, clientX = 100) => ({ target, timeStamp, clientX, clientY: 50 });
  const first = rollOf(null, turn(blank, 0));
  const next = rollOf(first, turn(knob, 100));
  expect(next.on).toBe(blank);
  expect(rollOf(next, turn(knob, 300)).on).toBe(blank); // counted from the turn before
  expect(rollOf(next, turn(knob, 600)).on).toBe(knob); // a pause
  expect(rollOf(next, turn(knob, 150, 140)).on).toBe(knob); // moved onto it
});
