import { describe, expect, it } from "vitest";
import { edgeSpeed } from "./edgeScroll";

describe("a drag at the edge of a view", () => {
  it("scrolls towards the edge, faster the nearer it is, and stands still elsewhere", () => {
    expect(edgeSpeed(500, 200, 0, 1000)).toBe(0);
    const near = edgeSpeed(980, 200, 0, 1000);
    expect(near).toBeGreaterThan(0);
    expect(edgeSpeed(1010, 200, 0, 1000)).toBeGreaterThan(near);
    expect(edgeSpeed(3000, 200, 0, 1000)).toBe(16);
    expect(edgeSpeed(10, 200, 0, 1000)).toBeLessThan(0);
  });

  it("waits when the drag began at the edge and has not gone towards it", () => {
    expect(edgeSpeed(990, 990, 0, 1000)).toBe(0);
    expect(edgeSpeed(985, 992, 0, 1000)).toBe(0);
    expect(edgeSpeed(999, 990, 0, 1000)).toBeGreaterThan(0);
  });
});
