import { describe, expect, it } from "vitest";
import { hintAt } from "./hint";

const el = (hint: string | null) => ({ closest: () => (hint === null ? null : { getAttribute: () => hint }) }) as unknown as Element;

describe("status bar hover hints", () => {
  it("read the nearest data-hint, and nothing without one", () => {
    expect(hintAt(el("Double-click a lane: new clip"))).toBe("Double-click a lane: new clip");
    expect(hintAt(el(null))).toBeNull();
    expect(hintAt(el(""))).toBeNull();
    expect(hintAt(null)).toBeNull();
  });
});
