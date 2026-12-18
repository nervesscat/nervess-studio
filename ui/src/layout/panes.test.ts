import { afterEach, describe, expect, it, vi } from "vitest";
import { drawerForPanes, isNarrowWindow, NARROW_QUERY, readPaneLayout, readStoredLayout, withWidePanes } from "./panes";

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

  it("reads a stored workspace layout only when every field is valid and sizes are within LIMITS", () => {
    const layout = {
      bottomTab: "pianoroll",
      bottomOpen: false,
      browserOpen: false,
      logOpen: true,
      browserWidth: 230,
      logWidth: 260,
      bottomHeight: 300,
    };
    expect(readStoredLayout({ ...layout, extra: "ignored" })).toEqual(layout);
    expect(readStoredLayout({ ...layout, browserWidth: 160, logWidth: 180, bottomHeight: 120 })).toEqual({
      ...layout,
      browserWidth: 160,
      logWidth: 180,
      bottomHeight: 120,
    });
    expect(readStoredLayout({ ...layout, browserWidth: 480, logWidth: 560, bottomHeight: 900 })).toEqual({
      ...layout,
      browserWidth: 480,
      logWidth: 560,
      bottomHeight: 900,
    });
    for (const bad of [
      { ...layout, browserWidth: 5000 },
      { ...layout, logWidth: 0.5 },
      { ...layout, bottomHeight: 999999 },
      { ...layout, bottomTab: "bogus" },
      { ...layout, bottomOpen: "yes" },
      { ...layout, browserWidth: "230" },
      { ...layout, logWidth: null },
    ]) {
      expect(readStoredLayout(bad), JSON.stringify(bad)).toBeNull();
    }
    expect(readStoredLayout({ bottomTab: "pianoroll" })).toBeNull();
    expect(readStoredLayout(null)).toBeNull();
  });

  it("detects a narrow window through matchMedia", () => {
    vi.stubGlobal("window", { matchMedia: (q: string) => ({ matches: q === NARROW_QUERY }) });
    expect(isNarrowWindow()).toBe(true);
    vi.stubGlobal("window", { matchMedia: () => ({ matches: false }) });
    expect(isNarrowWindow()).toBe(false);
    vi.stubGlobal("window", undefined);
    expect(isNarrowWindow()).toBe(false);
  });

  it("suggests the narrow drawer that fits a wide layout, one at a time", () => {
    expect(drawerForPanes({ browserOpen: true, logOpen: true })).toBe("browser");
    expect(drawerForPanes({ browserOpen: true, logOpen: false })).toBe("browser");
    expect(drawerForPanes({ browserOpen: false, logOpen: true })).toBe("log");
    expect(drawerForPanes({ browserOpen: false, logOpen: false })).toBeNull();
  });
});
