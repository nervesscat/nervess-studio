// Workspaces: Arrange, Edit, Mix and Sound design. Each keeps its own window layout (which
// panes are open, their sizes, the editor tab); a change made while in one stays with it, and
// switching back brings it back. Remembered per project (by its file), so a song reopens the
// way it was left. Pure but for the two storage helpers at the end.

import type { UiState } from "../store";
import { LIMITS } from "./sizes";

export type WorkspaceId = "arrange" | "edit" | "mix" | "sound";

export const WORKSPACES: { id: WorkspaceId; label: string; short: string; hint: string }[] = [
  { id: "arrange", label: "Arrange", short: "Arrange", hint: "The playlist gets the window" },
  { id: "edit", label: "Edit", short: "Edit", hint: "The piano roll tall under the playlist" },
  { id: "mix", label: "Mix", short: "Mix", hint: "The mixer tall, side panes away" },
  { id: "sound", label: "Sound design", short: "Sound", hint: "The device rack tall, the browser beside it" },
];

/** The UI fields a workspace owns. Everything else (snap, theme, folded groups) is global. */
export const LAYOUT_KEYS = ["bottomTab", "bottomOpen", "browserOpen", "logOpen", "browserWidth", "logWidth", "bottomHeight"] as const;
export type Layout = Pick<UiState, (typeof LAYOUT_KEYS)[number]>;

export const isWorkspaceId = (v: unknown): v is WorkspaceId => WORKSPACES.some((w) => w.id === v);

const tall = (windowH: number, share: number) =>
  Math.round(Math.min(LIMITS.bottomHeight.max, Math.max(LIMITS.bottomHeight.min, windowH * share)));

/** A workspace as it starts, for a window `windowH` px tall; pane widths stay as they are. */
export function defaultLayout(id: WorkspaceId, ui: Layout, windowH: number): Layout {
  const base = { ...pickLayout(ui) };
  switch (id) {
    case "arrange":
      return { ...base, bottomOpen: false, browserOpen: true, logOpen: true };
    case "edit":
      return { ...base, bottomOpen: true, bottomTab: "pianoroll", bottomHeight: tall(windowH, 0.55), browserOpen: true, logOpen: false };
    case "mix":
      return { ...base, bottomOpen: true, bottomTab: "mixer", bottomHeight: tall(windowH, 0.6), browserOpen: false, logOpen: false };
    case "sound":
      return { ...base, bottomOpen: true, bottomTab: "rack", bottomHeight: tall(windowH, 0.6), browserOpen: true, logOpen: false };
  }
}

export function pickLayout(ui: Layout): Layout {
  const out = {} as Record<string, unknown>;
  for (const k of LAYOUT_KEYS) out[k] = ui[k];
  return out as Layout;
}

/** One project's workspaces: which is showing, and the layout each was last left in. */
export interface ProjectWorkspaces {
  active: WorkspaceId;
  layouts: Partial<Record<WorkspaceId, Layout>>;
}

/** What the window shows when switching from the current layout to `to`. */
export function switchTo(
  ws: ProjectWorkspaces,
  current: Layout,
  to: WorkspaceId,
  windowH: number,
): { ws: ProjectWorkspaces; layout: Layout } {
  // The one being left keeps what it was changed to.
  const layouts = { ...ws.layouts, [ws.active]: pickLayout(current) };
  // Asking for the workspace already showing starts it over.
  const layout = to !== ws.active && layouts[to] ? layouts[to]! : defaultLayout(to, current, windowH);
  return { ws: { active: to, layouts: { ...layouts, [to]: layout } }, layout };
}

/** The current layout kept in the active workspace (after a splitter drag, a pane toggle). */
export function remember(ws: ProjectWorkspaces, current: Layout): ProjectWorkspaces {
  return { ...ws, layouts: { ...ws.layouts, [ws.active]: pickLayout(current) } };
}

/** The key a project's workspaces are kept under: its file, or one slot for unsaved songs. */
export const projectKey = (path: string | null | undefined) => path || "(unsaved)";

// Storage: one localStorage entry, most recent projects first, capped.
const KEY = "nervess.workspaces.v1";
export const MAX_PROJECTS = 50;

type Stored = { key: string; ws: ProjectWorkspaces }[];

function readAll(): Stored {
  try {
    const raw = globalThis.localStorage?.getItem(KEY);
    const v: unknown = raw ? JSON.parse(raw) : [];
    return Array.isArray(v) ? v.filter((e) => e && typeof e.key === "string" && isWorkspaceId(e.ws?.active)) : [];
  } catch {
    return [];
  }
}

export function loadWorkspaces(key: string): ProjectWorkspaces | null {
  return readAll().find((e) => e.key === key)?.ws ?? null;
}

export function saveWorkspaces(key: string, ws: ProjectWorkspaces) {
  try {
    const rest = readAll().filter((e) => e.key !== key);
    globalThis.localStorage?.setItem(KEY, JSON.stringify([{ key, ws }, ...rest].slice(0, MAX_PROJECTS)));
  } catch {
    /* no storage (tests, private mode) */
  }
}
