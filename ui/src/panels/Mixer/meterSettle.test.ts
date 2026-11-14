import { describe, expect, it } from "vitest";
import { floorDb, underScale } from "./meterSettle";

describe("meter settling", () => {
  it("counts every level under the scale's floor as the floor", () => {
    expect(floorDb(-300, -60)).toBe(-60);
    expect(floorDb(-60, -60)).toBe(-60);
    expect(floorDb(-12, -60)).toBe(-12);
  });

  it("is settled only once every bar and line is under the scale", () => {
    expect(underScale([-61, -80, -Infinity], -60)).toBe(true);
    expect(underScale([-61, -59.9, -80], -60)).toBe(false);
    expect(underScale([], -60)).toBe(true);
  });
});
