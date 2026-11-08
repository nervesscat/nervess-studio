// DOM writes from animation frames (playheads, the position display) that only touch the page
// when the value really changed. A write of the same text or transform still makes the browser
// recalculate style, lay out and repaint that part of the page every frame; skipping it keeps an
// idle or slow-moving display at no cost.

const last = new WeakMap<Element, string>();

function changed(el: Element, key: string): boolean {
  if (last.get(el) === key) return false;
  last.set(el, key);
  return true;
}

/**
 * Sets the element's text when it differs from what this helper last wrote. The text node is
 * kept and its data changed in place: replacing it (`textContent =`) also re-inserts a node,
 * which costs a style recalculation on top of the layout.
 */
export function writeText(el: HTMLElement | null | undefined, text: string): void {
  if (!el || !changed(el, text)) return;
  const node = el.firstChild;
  if (node && node.nodeType === 3 && !node.nextSibling) (node as Text).data = text;
  else el.textContent = text;
}

/**
 * Moves `el` to `x` px (rounded), hiding it outside `[-1, maxX]`. Only a changed pixel or
 * visibility is written.
 */
export function writeX(el: HTMLElement | null | undefined, x: number, maxX = Infinity): void {
  if (!el) return;
  const px = Math.round(x);
  const shown = x >= -1 && x <= maxX;
  // One key for both, so the common case (same pixel) is a single map lookup.
  if (!changed(el, shown ? `${px}` : "h")) return;
  if (shown) {
    el.style.transform = `translateX(${px}px)`;
    el.style.visibility = "visible";
  } else {
    el.style.visibility = "hidden";
  }
}

interface Glide {
  anim: Animation;
  x0: number;
  v: number;
}
const glides = new WeakMap<Element, Glide>();
/** How far ahead one glide runs before it would need restarting anyway. */
const GLIDE_MS = 60_000;
/** Drift (px) between the glide and where the element should be that restarts it. */
const GLIDE_SLACK = 1.5;

function stopGlide(el: HTMLElement) {
  const g = glides.get(el);
  if (!g) return;
  g.anim.cancel();
  glides.delete(el);
  // The inline transform under the animation is stale now: let writeX write it again.
  last.delete(el);
}

/**
 * Like `writeX`, for something moving at `v` px per ms (a playhead while playing): the
 * movement runs as a linear animation on the compositor, so the page is not restyled,
 * re-laid-out or re-layerized every frame. Called every frame, it only restarts the animation
 * when the element drifts from `x` (a seek, a loop wrap, a scroll or zoom) or `v` changes;
 * `v = 0` (stopped) pins it at `x`.
 */
export function glideX(el: HTMLElement | null | undefined, x: number, v: number, maxX = Infinity): void {
  if (!el) return;
  const shown = x >= -1 && x <= maxX;
  if (!shown || v === 0 || typeof el.animate !== "function") {
    stopGlide(el);
    writeX(el, x, maxX);
    return;
  }
  const g = glides.get(el);
  if (g && g.v === v) {
    const t = Number(g.anim.currentTime ?? 0);
    if (Math.abs(g.x0 + v * t - x) < GLIDE_SLACK) return;
  }
  g?.anim.cancel();
  if (!g) {
    el.style.visibility = "visible";
    last.set(el, "glide");
  }
  const anim = el.animate([{ transform: `translateX(${x}px)` }, { transform: `translateX(${x + v * GLIDE_MS}px)` }], {
    duration: GLIDE_MS,
    easing: "linear",
    fill: "forwards",
  });
  glides.set(el, { anim, x0: x, v });
}
