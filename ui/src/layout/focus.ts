/** Moves keyboard focus into a layout area (its `data-scope`), so its shortcuts apply. */
export function focusArea(scope: string) {
  const el = document.querySelector<HTMLElement>(`[data-scope="${scope}"]`);
  if (!el) return;
  // Prefer the panel's own focusable root (a canvas editor), else the area itself.
  const inner = el.querySelector<HTMLElement>("[tabindex]:not([tabindex='-1'])");
  (inner ?? el).focus({ preventScroll: true });
}
