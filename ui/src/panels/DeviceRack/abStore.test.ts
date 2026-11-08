import { describe, expect, it } from "vitest";
import { getAb, setAb } from "./abStore";

describe("shared A/B state", () => {
  it("is empty until set, then the same for every reader", () => {
    expect(getAb(41)).toEqual({ active: "a", a: null, b: null });
    setAb(41, { active: "b", a: { x: 1 }, b: { x: 2 } });
    expect(getAb(41).active).toBe("b");
    expect(getAb(42).active).toBe("a");
  });
});
