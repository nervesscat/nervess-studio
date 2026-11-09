import "./focus.css";

/** Moves keyboard focus into a layout area (its `data-scope`), so its shortcuts apply. */
export function focusArea(scope: string) {
  const el = document.querySelector<HTMLElement>(`[data-scope="${scope}"]`);
  if (!el) return;
  // Prefer the panel's own focusable root (a canvas editor), else the area itself.
  const inner = el.querySelector<HTMLElement>("[tabindex]:not([tabindex='-1'])");
  (inner ?? el).focus({ preventScroll: true });
}

/** The window's areas in reading order: browser, playlist, the editor tab showing, log. */
export const AREA_ORDER = ["browser", "playlist", "pianoroll", "mixer", "rack", "presets", "log"] as const;

/**
 * The area `dir` steps from `current` among those `shown`, wrapping; the first (or last) one
 * shown when focus is in none of them. Pure.
 */
export function nextArea(shown: readonly string[], current: string | null, dir: 1 | -1): string | null {
  const order = AREA_ORDER.filter((a) => shown.includes(a));
  if (order.length === 0) return null;
  const i = current === null ? -1 : order.indexOf(current as (typeof AREA_ORDER)[number]);
  if (i < 0) return dir === 1 ? order[0] : order[order.length - 1];
  return order[(i + dir + order.length) % order.length];
}

/** The areas on screen now (an editor tab that is hidden does not count). */
function shownAreas(): string[] {
  return AREA_ORDER.filter((a) => {
    const el = document.querySelector<HTMLElement>(`[data-scope="${a}"]`);
    return !!el && !el.hidden && el.offsetParent !== null;
  });
}

/** The area holding keyboard focus, if any. */
function currentArea(): string | null {
  for (let n: Element | null = document.activeElement; n; n = n.parentElement) {
    const s = n.getAttribute("data-scope");
    if (s && (AREA_ORDER as readonly string[]).includes(s)) return s;
  }
  return null;
}

/** Ctrl+F6 / Ctrl+Shift+F6: keyboard focus to the next (previous) panel on screen. */
export function cycleArea(dir: 1 | -1) {
  const to = nextArea(shownAreas(), currentArea(), dir);
  if (to) focusArea(to);
}
