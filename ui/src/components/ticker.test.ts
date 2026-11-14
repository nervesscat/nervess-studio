import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// A hand-cranked frame clock and IntersectionObserver, so the loop's scheduling can be watched.
let queued: ((now: number) => void)[] = [];
let observers: { cb: IntersectionObserverCallback; els: Set<Element> }[] = [];
const frame = (now = 0) => {
  const run = queued;
  queued = [];
  for (const f of run) f(now);
};
const setShown = (el: Element, shown: boolean) => {
  for (const o of observers)
    if (o.els.has(el)) o.cb([{ target: el, isIntersecting: shown } as IntersectionObserverEntry], {} as IntersectionObserver);
};

beforeEach(() => {
  vi.resetModules();
  queued = [];
  observers = [];
  vi.stubGlobal("requestAnimationFrame", (f: (now: number) => void) => queued.push(f));
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      o: { cb: IntersectionObserverCallback; els: Set<Element> };
      constructor(cb: IntersectionObserverCallback) {
        this.o = { cb, els: new Set() };
        observers.push(this.o);
      }
      observe(el: Element) {
        this.o.els.add(el);
      }
      unobserve(el: Element) {
        this.o.els.delete(el);
      }
    },
  );
});
afterEach(() => vi.unstubAllGlobals());

describe("onFrame", () => {
  it("stops asking for frames once every tick settles, and wakes again", async () => {
    const { onFrame, wakeFrames } = await import("./ticker");
    let busy = 3;
    const tick = vi.fn(() => (busy-- > 0 ? undefined : false));
    const off = onFrame(tick);
    for (let i = 0; i < 6; i++) frame();
    // Three busy frames, then the one that settled; nothing queued after it.
    expect(tick).toHaveBeenCalledTimes(4);
    expect(queued).toHaveLength(0);
    wakeFrames();
    expect(queued).toHaveLength(1);
    frame();
    expect(tick).toHaveBeenCalledTimes(5);
    off();
    wakeFrames();
    expect(queued).toHaveLength(0);
  });

  it("keeps the loop alive while any tick is busy", async () => {
    const { onFrame } = await import("./ticker");
    const quiet = vi.fn(() => false);
    const busy = vi.fn(() => undefined);
    onFrame(quiet);
    const off = onFrame(busy);
    for (let i = 0; i < 5; i++) frame();
    expect(quiet).toHaveBeenCalledTimes(5);
    off();
    frame();
    frame();
    expect(quiet).toHaveBeenCalledTimes(6);
  });

  it("skips a watched element's ticks while it is hidden", async () => {
    const { onFrame, isShown } = await import("./ticker");
    const el = {} as Element;
    const tick = vi.fn();
    const off = onFrame(tick, el);
    frame();
    expect(tick).toHaveBeenCalledTimes(1);
    setShown(el, false);
    expect(isShown(el)).toBe(false);
    frame();
    expect(tick).toHaveBeenCalledTimes(1);
    // A hidden widget counts as settled: the loop goes idle...
    expect(queued).toHaveLength(0);
    // ...and showing it again wakes the loop.
    setShown(el, true);
    frame();
    expect(tick).toHaveBeenCalledTimes(2);
    off();
    expect(observers[0].els.size).toBe(0);
  });

  it("watches an element once for several widgets", async () => {
    const { onFrame } = await import("./ticker");
    const el = {} as Element;
    const a = onFrame(() => undefined, el);
    const b = onFrame(() => undefined, el);
    a();
    expect(observers[0].els.has(el)).toBe(true);
    b();
    expect(observers[0].els.has(el)).toBe(false);
  });
});

describe("setFrameCap", () => {
  it("ticks at the cap, and sleeps on a timer between the frames it skips", async () => {
    const { onFrame, setFrameCap } = await import("./ticker");
    const timers: (() => void)[] = [];
    vi.stubGlobal("setTimeout", (f: () => void) => timers.push(f));
    setFrameCap(20);
    const tick = vi.fn();
    onFrame(tick);
    frame(0);
    expect(tick).toHaveBeenCalledTimes(1);
    // 16 ms later, a display frame: too soon for 20 fps, so no tick and no rAF, only a timer.
    frame(16);
    expect(tick).toHaveBeenCalledTimes(1);
    expect(queued).toHaveLength(0);
    expect(timers).toHaveLength(1);
    timers[0]();
    frame(51);
    expect(tick).toHaveBeenCalledTimes(2);
    setFrameCap(null);
    vi.unstubAllGlobals();
  });
});
