import { expect, it } from "vitest";
import { wheelTurn } from "./wheel";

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
