import { describe, expect, it } from "vitest";
import { contextTarget } from "./contextKey";

const el = (id: string, row: Element | null = null) => ({ id, querySelector: () => row }) as unknown as Element;

describe("keyboard context menu", () => {
  it("goes to the focused list's highlighted row, else the focused element", () => {
    const cur = el("cur");
    expect(contextTarget(el("list", cur))).toBe(cur);
    const b = el("b");
    expect(contextTarget(b)).toBe(b);
  });
  it("goes nowhere with nothing focused", () => {
    const body = el("body");
    expect(contextTarget(body, body)).toBeNull();
    expect(contextTarget(null)).toBeNull();
  });
});
