// Which side each side pane docks on: the browser left and the log right (the default), or
// swapped. Kept per browser, apart from the UI state so a layout reset leaves it alone.

import { create } from "zustand";

const KEY = "nervess.dock.v1";

function load(): boolean {
  try {
    return globalThis.localStorage?.getItem(KEY) === "swapped";
  } catch {
    return false;
  }
}

export const useDock = create<{ swapped: boolean }>(() => ({ swapped: load() }));

export function toggleDock() {
  const swapped = !useDock.getState().swapped;
  useDock.setState({ swapped });
  try {
    globalThis.localStorage?.setItem(KEY, swapped ? "swapped" : "default");
  } catch {
    /* no storage */
  }
}

/** The side a pane sits on, and the drag sign that grows it, for the dock in effect. */
export function dockSide(pane: "browser" | "log", swapped: boolean): { side: "left" | "right"; grow: 1 | -1 } {
  const left = (pane === "browser") !== swapped;
  return left ? { side: "left", grow: 1 } : { side: "right", grow: -1 };
}
