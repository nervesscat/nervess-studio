import { useEffect, useRef } from "react";

/**
 * A wheel handler that may prevent the page scrolling: React's own wheel listeners are
 * passive, so this attaches one directly. `onWheel` gets +1 for each step up, -1 down.
 */
export function useWheel<T extends Element>(onWheel: (dir: number, fine: boolean) => void) {
  const ref = useRef<T>(null);
  const cb = useRef(onWheel);
  cb.current = onWheel;
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const h = (e: Event) => {
      const w = e as WheelEvent;
      if (!w.deltaY) return;
      w.preventDefault();
      cb.current(w.deltaY < 0 ? 1 : -1, w.shiftKey);
    };
    el.addEventListener("wheel", h, { passive: false });
    return () => el.removeEventListener("wheel", h);
  }, []);
  return ref;
}
