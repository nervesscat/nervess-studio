import { useEffect, useRef } from "react";
import { wheelTurnOn } from "../components/wheel";

/**
 * A wheel handler that may prevent the page scrolling: React's own wheel listeners are
 * passive, so this attaches one directly. `onWheel` gets +1 for each step up, -1 down;
 * while `active()` is false the wheel scrolls as usual.
 */
export function useWheel<T extends Element>(onWheel: (dir: number, fine: boolean) => void, active: () => boolean = () => true) {
  const ref = useRef<T>(null);
  const cb = useRef(onWheel);
  cb.current = onWheel;
  const on = useRef(active);
  on.current = active;
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const h = (e: Event) => {
      const w = e as WheelEvent;
      // Not over anything it edits: let the page scroll.
      const turn = wheelTurnOn(el, w);
      if (!turn || !on.current()) return;
      w.preventDefault();
      cb.current(turn, w.shiftKey);
    };
    el.addEventListener("wheel", h, { passive: false });
    return () => el.removeEventListener("wheel", h);
  }, []);
  return ref;
}
