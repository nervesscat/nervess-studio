// Side-pane layout persistence and narrow drawers: a narrow window shows the side panes as
// drawers over the centre, so their open state there is transient and never overwrites the wide
// layout the UI store keeps.

export interface PaneLayout {
  browserOpen: boolean;
  logOpen: boolean;
}

export type SidePaneId = "browser" | "log";

export const NARROW_QUERY = "(max-width: 720px)";

/** True when the window is narrow enough that the side panes are drawers over the centre. */
export function isNarrowWindow(): boolean {
  try {
    return typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia(NARROW_QUERY).matches;
  } catch {
    return false;
  }
}

/** The two pane flags read from a save, when both are booleans. */
export function readPaneLayout(value: unknown): PaneLayout | null {
  if (!value || typeof value !== "object") return null;
  const v = value as Record<string, unknown>;
  if (typeof v.browserOpen !== "boolean" || typeof v.logOpen !== "boolean") return null;
  return { browserOpen: v.browserOpen, logOpen: v.logOpen };
}

/** What to save: a narrow window keeps the wide layout's pane flags in place of its drawers. */
export function withWidePanes<T extends PaneLayout>(ui: T, narrow: boolean, wide: PaneLayout): T {
  return narrow ? { ...ui, ...wide } : ui;
}

/** The narrow drawer a wide pane layout suggests: the browser first, then the log, else none. */
export function drawerForPanes(layout: PaneLayout): SidePaneId | null {
  return layout.browserOpen ? "browser" : layout.logOpen ? "log" : null;
}
