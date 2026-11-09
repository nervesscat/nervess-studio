// Shift+F10 / the Menu key: the right-click menu of what has keyboard focus, as on any desktop.
// The focused element's highlighted row (a browser or preset cursor, a selected option) gets
// the event if it has one, else the focused element itself, at its lower left corner, so the
// panel's own right-click handler decides what to show.

/** The element a keyboard context-menu request goes to, from the focused one. */
export function contextTarget(focused: Element | null, body: Element | null = globalThis.document?.body ?? null): Element | null {
  if (!focused || focused === body) return null;
  const row = focused.querySelector(".is-cursor, [aria-selected='true'], .is-selected");
  return row ?? focused;
}

/** Sends a `contextmenu` event to the focused item; true when one was sent. */
export function openContextMenuForFocus(): boolean {
  const el = contextTarget(document.activeElement);
  if (!el) return false;
  const r = el.getBoundingClientRect();
  const x = Math.round(r.left + Math.min(16, r.width / 2));
  const y = Math.round(r.top + Math.min(r.height, 24));
  el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 2 }));
  return true;
}
