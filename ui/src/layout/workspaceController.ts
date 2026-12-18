// Ties the workspaces (workspaces.ts) to the store: switching, remembering layout changes in
// the active workspace, and bringing back a project's workspaces when it opens.

import { DEFAULT_UI, savedUi, useStudio } from "../store";
import { focusArea } from "./focus";
import { readPaneLayout, type PaneLayout } from "./panes";
import { LIMITS } from "./sizes";
import {
  isWorkspaceId,
  loadWorkspaces,
  pickLayout,
  projectKey,
  remember,
  saveWorkspaces,
  switchTo,
  type Layout,
  type ProjectWorkspaces,
  type WorkspaceId,
  LAYOUT_KEYS,
} from "./workspaces";

const st = () => useStudio.getState();
const keyNow = () => projectKey(st().project?.file?.path);
const wsFor = (key: string): ProjectWorkspaces => loadWorkspaces(key) ?? { active: st().ui.workspace, layouts: {} };

/**
 * The latest wide pane layout for the workspace this window shows: the UI save (written on every
 * change) when it names the same workspace, else that workspace's stored layout.
 */
export function latestWidePanes(): PaneLayout | null {
  const active = st().ui.workspace;
  const saved = savedUi();
  if (saved) {
    const storedWs = isWorkspaceId(saved.workspace) ? saved.workspace : DEFAULT_UI.workspace;
    if (storedWs === active) {
      const panes = readPaneLayout(saved);
      if (panes) return panes;
    }
  }
  const ws = loadWorkspaces(keyNow());
  const layouts = ws?.layouts && typeof ws.layouts === "object" ? (ws.layouts as Record<string, unknown>) : null;
  return readPaneLayout(layouts?.[active]);
}

/** Shows workspace `id` (the one showing starts over), keeping the one left as it was. */
export function applyWorkspace(id: WorkspaceId) {
  const key = keyNow();
  const { ws, layout } = switchTo(wsFor(key), pickLayout(st().ui), id, window.innerHeight);
  saveWorkspaces(key, ws);
  st().setLayout({ ...layout, workspace: id });
  if (layout.bottomOpen && id !== "arrange") requestAnimationFrame(() => focusArea(layout.bottomTab));
  else requestAnimationFrame(() => focusArea("playlist"));
}

const sameLayout = (a: Layout, b: Layout) => LAYOUT_KEYS.every((k) => a[k] === b[k]);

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

/** A fully shaped stored layout: the seven layout fields each of its type; extras are ignored. */
function readLayout(value: unknown): Layout | null {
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

/**
 * Keeps layout changes in the active workspace and, when another project file opens, shows
 * the workspace it was left in. Returns the uninstall.
 */
export function installWorkspaces(): () => void {
  let key = keyNow();
  let last = pickLayout(st().ui);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const flush = () => {
    clearTimeout(timer);
    timer = undefined;
    saveWorkspaces(key, remember({ ...wsFor(key), active: st().ui.workspace }, last));
  };
  const unsubscribe = useStudio.subscribe((s) => {
    const nextKey = projectKey(s.project?.file?.path);
    if (nextKey !== key) {
      // Leaving a project: it keeps its layout. Then the one opened gets its own back.
      if (timer) flush();
      key = nextKey;
      if (s.drawer !== null) st().setDrawer(null);
      const ws = loadWorkspaces(key);
      // A new project (or one never seen here, or just saved under a name) keeps the window.
      if (!ws) {
        last = pickLayout(s.ui);
        saveWorkspaces(key, { active: s.ui.workspace, layouts: { [s.ui.workspace]: last } });
        return;
      }
      const layouts = ws.layouts && typeof ws.layouts === "object" ? (ws.layouts as Record<string, unknown>) : null;
      const stored = layouts?.[ws.active];
      const layout = readLayout(stored);
      last = layout ?? pickLayout(s.ui);
      if (layout || ws.active !== s.ui.workspace) st().setUi({ ...last, workspace: ws.active });
      return;
    }
    const now = pickLayout(s.ui);
    if (sameLayout(now, last)) return;
    last = now;
    // Splitter drags arrive per frame: write once they settle.
    clearTimeout(timer);
    timer = setTimeout(flush, 400);
  });
  const onUnload = () => timer && flush();
  window.addEventListener("beforeunload", onUnload);
  return () => {
    if (timer) flush();
    unsubscribe();
    window.removeEventListener("beforeunload", onUnload);
  };
}
