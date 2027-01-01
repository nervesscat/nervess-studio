// Escape in the middle of a drag takes it back, whatever is dragged: the control that holds the
// pointer is told the drag is off (`pointercancel`, which a touch screen sends too), and the key
// does nothing else, so the selection stays.

/** Installs it; returns the uninstall. */
export function installCancelDrag(): () => void {
  let held: { el: Element; id: number } | null = null;
  const got = (e: PointerEvent) => void (held = { el: e.target as Element, id: e.pointerId });
  const lost = () => void (held = null);
  // The button is still down: what its release would click is not meant any more.
  const swallow = (e: MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
  };
  const released = () => setTimeout(() => window.removeEventListener("click", swallow, true));
  const key = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !held) return;
    const { el, id } = held;
    e.preventDefault();
    e.stopImmediatePropagation();
    el.dispatchEvent(new PointerEvent("pointercancel", { pointerId: id, bubbles: true }));
    if (el.hasPointerCapture(id)) el.releasePointerCapture(id);
    held = null;
    window.addEventListener("click", swallow, true);
    window.addEventListener("pointerup", released, { once: true, capture: true });
  };
  document.addEventListener("gotpointercapture", got);
  document.addEventListener("lostpointercapture", lost);
  window.addEventListener("keydown", key, true);
  return () => {
    document.removeEventListener("gotpointercapture", got);
    document.removeEventListener("lostpointercapture", lost);
    window.removeEventListener("keydown", key, true);
    window.removeEventListener("click", swallow, true);
  };
}
