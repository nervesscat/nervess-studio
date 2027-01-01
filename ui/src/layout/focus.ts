import { isTextTarget } from "../shortcuts/keys";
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

let last: { area: string; el: HTMLElement } | null = null;

/** The panel used last, while it shows: where a menu's Copy or Delete goes, as the keys do. */
export const lastArea = (): string | null => (last && shownAreas().includes(last.area) ? last.area : null);

/**
 * Keys go on working in the panel used last. The focus is lost with whatever held it: the palette
 * or a dialog that closes, a menu, a button that goes away. The next key then finds the page
 * itself, where no panel's keys answer; this puts the focus back first. Not while a dialog is open.
 *
 * A dropdown lets go of the focus once something was picked in it with the mouse: it kept every
 * key, so Space opened it again instead of playing. Reached with the keyboard, it keeps the focus.
 */
export function keepFocus(): () => void {
  const onFocus = () => {
    const area = currentArea();
    if (area) last = { area, el: document.activeElement as HTMLElement };
  };
  const onKey = () => {
    if (document.activeElement && document.activeElement !== document.body) return;
    if (!last || !shownAreas().includes(last.area) || document.querySelector('[role="dialog"]')) return;
    // Back to what had it; the panel itself when that is gone, or was a field (typing does not
    // start again by itself).
    if (last.el.isConnected && !isTextTarget(last.el)) last.el.focus({ preventScroll: true });
    else focusArea(last.area);
  };
  let clicked: EventTarget | null = null;
  const onPointer = (e: PointerEvent) => (clicked = e.target);
  const onAnyKey = () => (clicked = null);
  const onChange = (e: Event) => {
    const el = e.target;
    if (el instanceof HTMLSelectElement && el === clicked && !el.closest('[role="dialog"]')) el.blur();
  };
  window.addEventListener("pointerdown", onPointer, true);
  window.addEventListener("keydown", onAnyKey, true);
  window.addEventListener("change", onChange);
  window.addEventListener("focusin", onFocus);
  window.addEventListener("keydown", onKey, true);
  return () => {
    window.removeEventListener("pointerdown", onPointer, true);
    window.removeEventListener("keydown", onAnyKey, true);
    window.removeEventListener("change", onChange);
    window.removeEventListener("focusin", onFocus);
    window.removeEventListener("keydown", onKey, true);
  };
}
