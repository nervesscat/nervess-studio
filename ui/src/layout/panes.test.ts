import { afterEach, describe, expect, it, vi } from "vitest";
import { isNarrowWindow, NARROW_QUERY, readPaneLayout, withWidePanes } from "./panes";

describe("side pane layout persistence", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  const wide = { browserOpen: true, logOpen: true };

  it("keeps the wide pane flags in a narrow window's save", () => {
    const ui = { browserOpen: false, logOpen: true, theme: "daylight" };
    expect(withWidePanes(ui, true, wide)).toEqual({ browserOpen: true, logOpen: true, theme: "daylight" });
    expect(withWidePanes(ui, false, wide)).toBe(ui);
  });

  it("reads pane flags from a save only when both are booleans", () => {
    expect(readPaneLayout({ browserOpen: false, logOpen: true, theme: "x" })).toEqual({ browserOpen: false, logOpen: true });
    expect(readPaneLayout({ browserOpen: "yes", logOpen: true })).toBeNull();
    expect(readPaneLayout({ browserOpen: true })).toBeNull();
    expect(readPaneLayout(null)).toBeNull();
  });

  it("detects a narrow window through matchMedia", () => {
    vi.stubGlobal("window", { matchMedia: (q: string) => ({ matches: q === NARROW_QUERY }) });
    expect(isNarrowWindow()).toBe(true);
    vi.stubGlobal("window", { matchMedia: () => ({ matches: false }) });
    expect(isNarrowWindow()).toBe(false);
    vi.stubGlobal("window", undefined);
    expect(isNarrowWindow()).toBe(false);
  });
});
