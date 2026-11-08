// A window onto a long list of equal-height rows: only the rows in (or near) the scroll box are
// rendered, with spacers standing in for the rest. Thousands of factory presets cost the DOM a
// screenful, so showing the tab or changing the theme does not lay out every one of them.

import { useLayoutEffect, useState, type RefObject } from "react";

export interface VirtualRows {
  /** First row to render. */
  start: number;
  /** One past the last row to render. */
  end: number;
  /** Heights (px) of the spacers before and after the rendered rows. */
  before: number;
  after: number;
}

/** Assumed until the box is measured (and while it is hidden): about a screenful. */
const FALLBACK_H = 800;

/** The rows `[start, end)` of `count` rows of `rowH` px to render in the scroll box `box`. */
export function rowWindow(scrollTop: number, boxH: number, count: number, rowH: number, overscan: number): VirtualRows {
  const h = boxH > 0 ? boxH : FALLBACK_H;
  // Snapped to `overscan` rows, so scrolling re-renders the list every few rows, not every pixel.
  const first = Math.floor(Math.max(0, scrollTop) / rowH);
  const snapped = Math.floor(first / overscan) * overscan;
  const start = Math.max(0, Math.min(count, snapped - overscan));
  const end = Math.min(count, snapped + Math.ceil(h / rowH) + 2 * overscan);
  return { start, end: Math.max(start, end), before: start * rowH, after: Math.max(0, count - Math.max(start, end)) * rowH };
}

export function useVirtualRows(box: RefObject<HTMLElement | null>, count: number, rowH: number, overscan = 12): VirtualRows {
  const [view, setView] = useState({ top: 0, h: 0 });
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return undefined;
    let shown = rowWindow(el.scrollTop, el.clientHeight, count, rowH, overscan);
    const read = () => {
      const next = rowWindow(el.scrollTop, el.clientHeight, count, rowH, overscan);
      if (next.start === shown.start && next.end === shown.end) return;
      shown = next;
      setView({ top: el.scrollTop, h: el.clientHeight });
    };
    setView({ top: el.scrollTop, h: el.clientHeight });
    el.addEventListener("scroll", read, { passive: true });
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(read);
    ro?.observe(el);
    return () => {
      el.removeEventListener("scroll", read);
      ro?.disconnect();
    };
  }, [box, count, rowH, overscan]);
  return rowWindow(view.top, view.h, count, rowH, overscan);
}
