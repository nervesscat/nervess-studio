// The context menu's model: what is open, and pure helpers for placing and navigating it.
// Menus never edit the project themselves: an item's `run` calls the same commands a panel would.

import { create } from "zustand";

export interface MenuItem {
  label: string;
  /** Shortcut shown on the right (display only). */
  keys?: string;
  disabled?: boolean;
  /** Destructive (delete, remove): drawn in the danger colour. */
  danger?: boolean;
  /** A toggle's state: drawn with a check mark. */
  checked?: boolean;
  run?: () => void;
  /** A submenu, opened by hover or ArrowRight. */
  items?: MenuEntry[];
}

export const SEPARATOR = "separator" as const;
export type MenuEntry = MenuItem | typeof SEPARATOR;

interface MenuState {
  menu: { seq: number; x: number; y: number; items: MenuEntry[] } | null;
}

export const useContextMenu = create<MenuState>(() => ({ menu: null }));

/** Opens a menu at client coordinates (it is clamped to the viewport when drawn). */
export function openContextMenu(x: number, y: number, items: MenuEntry[]) {
  if (!items.some(isItem)) return;
  useContextMenu.setState((s) => ({ menu: { seq: (s.menu?.seq ?? 0) + 1, x, y, items } }));
}

export function closeContextMenu() {
  if (useContextMenu.getState().menu) useContextMenu.setState({ menu: null });
}

export const isItem = (e: MenuEntry): e is MenuItem => e !== SEPARATOR;
const enabled = (e: MenuEntry | undefined): e is MenuItem => !!e && isItem(e) && !e.disabled;

/**
 * The next enabled item from `from` in direction `dir`, wrapping; `from = -1` with `dir = 1`
 * gives the first. Returns -1 when nothing is enabled.
 */
export function stepIndex(entries: readonly MenuEntry[], from: number, dir: 1 | -1): number {
  const n = entries.length;
  for (let k = 1; k <= n; k++) {
    const i = (((from + dir * k) % n) + n) % n;
    if (enabled(entries[i])) return i;
  }
  return -1;
}

/**
 * Where a `w` x `h` menu opened at (x, y) sits inside a `vw` x `vh` viewport: flipped to the
 * left / above the point when it would overflow, then pushed inside with a small margin.
 * `alt` is the x to flip to (a submenu opens left of its parent rather than over it).
 */
export function placeMenu(x: number, y: number, w: number, h: number, vw: number, vh: number, alt = x, margin = 4) {
  let left = x + w > vw - margin ? alt - w : x;
  let top = y + h > vh - margin ? y - h : y;
  left = Math.max(margin, Math.min(left, vw - w - margin));
  top = Math.max(margin, Math.min(top, vh - h - margin));
  return { left, top };
}

/** Drops leading, trailing and doubled separators (items left out by conditions leave gaps). */
export function tidyEntries(entries: readonly (MenuEntry | false | null | undefined)[]): MenuEntry[] {
  const out: MenuEntry[] = [];
  for (const e of entries) {
    if (!e) continue;
    if (e === SEPARATOR && (out.length === 0 || out[out.length - 1] === SEPARATOR)) continue;
    out.push(e);
  }
  while (out[out.length - 1] === SEPARATOR) out.pop();
  return out;
}
