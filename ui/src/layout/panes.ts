// Side-pane layout persistence and narrow drawers: a narrow window shows the side panes as
// drawers over the centre, so their open state there is transient and never overwrites the wide
// layout the UI store keeps.

import { LIMITS } from "./sizes";
import { LAYOUT_KEYS, type Layout } from "./workspaces";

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

const BOTTOM_TABS: readonly Layout["bottomTab"][] = [
  "pianoroll",
  "mixer",
  "rack",
  "presets",
  "taste",
  "input",
  "controllers",
  "midimon",
  "routing",
];
const isBottomTab = (v: unknown): v is Layout["bottomTab"] =>
  typeof v === "string" && (BOTTOM_TABS as readonly string[]).includes(v);
const isPaneSize = (key: keyof typeof LIMITS, v: unknown): v is number =>
  typeof v === "number" && Number.isFinite(v) && v >= LIMITS[key].min && v <= LIMITS[key].max;

/** A fully shaped stored workspace layout: the seven layout fields each of its type and its pane
 * sizes within LIMITS; extras are ignored. Null for anything else. */
export function readStoredLayout(value: unknown): Layout | null {
  if (!value || typeof value !== "object") return null;
  const v = value as Record<string, unknown>;
  const panes = readPaneLayout(v);
  if (!panes || !LAYOUT_KEYS.every((k) => Object.prototype.hasOwnProperty.call(v, k))) return null;
  const { bottomTab, bottomOpen, browserWidth, logWidth, bottomHeight } = v;
  if (!isBottomTab(bottomTab) || typeof bottomOpen !== "boolean") return null;
  if (!isPaneSize("browserWidth", browserWidth) || !isPaneSize("logWidth", logWidth) || !isPaneSize("bottomHeight", bottomHeight)) return null;
  return {
    bottomTab,
    bottomOpen,
    browserOpen: panes.browserOpen,
    logOpen: panes.logOpen,
    browserWidth,
    logWidth,
    bottomHeight,
  };
}
