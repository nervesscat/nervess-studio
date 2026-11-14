// One requestAnimationFrame loop shared by every animated widget (meters, playheads, the position
// display), so twenty meters cost one frame callback instead of twenty, and nothing re-renders
// React at 30-60 Hz. A widget that passes its element only ticks while that element is on screen:
// a meter in a hidden editor tab, a collapsed pane or scrolled out of view costs nothing.
//
// A tick that returns `false` has settled (a meter fallen to silence, a playhead that has
// stopped): once every tick has, the loop stops asking for frames, so a quiet studio costs no
// frames at all. `wakeFrames()` starts it again; the socket calls it for every meter, transport
// and project message and the store whenever the transport changes.

/** Return `false` when there is nothing left to animate until something wakes the loop. */
type Tick = (now: number) => boolean | void;

const ticks = new Set<Tick>();
let frame = 0;
/** Frames per second the loop may tick at (`null`: the display's rate), set by the profile. */
let cap: number | null = null;
/** When the loop last ticked, and the timer that wakes it when the cap's next frame is due. */
let last = -Infinity;
let timer = 0;

/** Watched elements: whether each is on screen (unknown counts as shown), and how many watch it. */
const visible = new Map<Element, { shown: boolean; users: number }>();
let observer: IntersectionObserver | null | undefined;

function watcher(): IntersectionObserver | null {
  if (observer === undefined) {
    observer =
      typeof IntersectionObserver === "undefined"
        ? null
        : new IntersectionObserver((entries) => {
            for (const e of entries) {
              const v = visible.get(e.target);
              if (v) v.shown = e.isIntersecting;
            }
            wakeFrames();
          });
  }
  return observer;
}

function loop(now: number) {
  frame = 0;
  const gap = cap ? 1000 / cap : 0;
  const wait = gap - (now - last);
  if (gap && wait > 1) {
    // Too soon for a capped frame: sleep until it is due, without waking the page for each
    // display frame in between.
    timer = setTimeout(() => {
      timer = 0;
      frame = requestAnimationFrame(loop);
    }, wait) as unknown as number;
    return;
  }
  last = now;
  let busy = false;
  for (const t of ticks) if (t(now) !== false) busy = true;
  if (busy) frame = requestAnimationFrame(loop);
}

/** Runs the frame loop again (from the next frame) if it had gone idle. */
export function wakeFrames(): void {
  if (!frame && !timer && ticks.size && typeof requestAnimationFrame !== "undefined") frame = requestAnimationFrame(loop);
}

/**
 * Caps the loop's frames per second (`null`: the display's rate). Skipped frames are timer-scheduled,
 * so a capped page is not woken for every display frame.
 */
export function setFrameCap(fps: number | null): void {
  cap = fps && fps > 0 ? fps : null;
}

/**
 * Calls `tick` every animation frame until the returned function is called. With `el`, frames
 * are skipped while `el` is hidden (`display: none`, a closed tab) or outside the viewport.
 */
export function onFrame(tick: Tick, el?: Element | null): () => void {
  let t = tick;
  const io = el ? watcher() : null;
  if (el && io) {
    let v = visible.get(el);
    if (!v) {
      v = { shown: true, users: 0 };
      visible.set(el, v);
      io.observe(el);
    }
    v.users++;
    const state = v;
    // Hidden: settled, so an idle page with a hidden meter stops too.
    t = (now) => (state.shown ? tick(now) : false);
  }
  ticks.add(t);
  wakeFrames();
  return () => {
    if (!ticks.delete(t)) return;
    const v = el && io ? visible.get(el) : undefined;
    if (el && io && v && --v.users === 0) {
      visible.delete(el);
      io.unobserve(el);
    }
  };
}

/** Whether `el` is on screen, as far as the frame loop knows (true when not watched). */
export function isShown(el: Element): boolean {
  return visible.get(el)?.shown ?? true;
}
