import { describe, expect, it } from "vitest";
import { rowWindow } from "./useVirtualRows";

describe("rowWindow", () => {
  it("covers the visible rows with some to spare, and spacers for the rest", () => {
    const w = rowWindow(2000, 400, 5000, 20, 10);
    // Rows 100..120 are visible.
    expect(w.start).toBeLessThanOrEqual(100);
    expect(w.end).toBeGreaterThanOrEqual(120);
    expect(w.end - w.start).toBeLessThan(60);
    expect(w.before).toBe(w.start * 20);
    expect(w.before + (w.end - w.start) * 20 + w.after).toBe(5000 * 20);
  });

  it("moves only every few rows", () => {
    expect(rowWindow(2000, 400, 5000, 20, 10)).toEqual(rowWindow(2060, 400, 5000, 20, 10));
    expect(rowWindow(2000, 400, 5000, 20, 10)).not.toEqual(rowWindow(2400, 400, 5000, 20, 10));
  });

  it("stays inside the list", () => {
    expect(rowWindow(0, 400, 5, 20, 10)).toEqual({ start: 0, end: 5, before: 0, after: 0 });
    const end = rowWindow(99_999, 400, 300, 20, 10);
    expect(end.end).toBe(300);
    expect(end.after).toBe(0);
    expect(rowWindow(0, 0, 0, 20, 10)).toEqual({ start: 0, end: 0, before: 0, after: 0 });
  });

  it("renders a screenful while the box is hidden or not measured", () => {
    const w = rowWindow(0, 0, 5000, 20, 10);
    expect(w.start).toBe(0);
    expect(w.end).toBeGreaterThanOrEqual(40);
  });
});
