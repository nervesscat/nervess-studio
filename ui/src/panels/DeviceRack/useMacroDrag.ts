import { useRef, useState } from "react";
import type { PointerEvent } from "react";
import { dragAmount } from "./macros";

/**
 * Drag a macro button up or down to choose how much: the amount shows while dragging,
 * `preview` runs (at most every 150 ms) as it changes, and releasing applies it once, as one
 * undo step. A press without a drag is left to the button's click.
 */
export function useMacroDrag(apply: (id: string, amount: number) => void, preview: (id: string, amount: number) => void) {
  const [drag, setDrag] = useState<{ id: string; amount: number } | null>(null);
  const start = useRef<{ id: string; y: number; moved: boolean; amount: number; last: number; at: number } | null>(null);
  const swallowClick = useRef(false);

  const handlers = (id: string) => ({
    onPointerDown: (e: PointerEvent<HTMLButtonElement>) => {
      if (e.button !== 0) return;
      start.current = { id, y: e.clientY, moved: false, amount: 0, last: 0, at: 0 };
      e.currentTarget.setPointerCapture?.(e.pointerId);
    },
    onPointerMove: (e: PointerEvent<HTMLButtonElement>) => {
      const s = start.current;
      if (!s || s.id !== id) return;
      const dy = s.y - e.clientY;
      if (!s.moved && Math.abs(dy) < 4) return;
      s.moved = true;
      const amount = dragAmount(dy);
      s.amount = amount;
      setDrag({ id, amount });
      const now = Date.now();
      if (amount !== s.last && amount !== 0 && now - s.at > 150) {
        s.last = amount;
        s.at = now;
        preview(id, amount);
      }
    },
    onPointerUp: () => {
      const s = start.current;
      start.current = null;
      if (!s || s.id !== id || !s.moved) return;
      swallowClick.current = true;
      const amount = s.amount;
      setDrag(null);
      if (amount !== 0) apply(id, amount);
    },
    onPointerCancel: () => {
      start.current = null;
      setDrag(null);
    },
    /** Wrap the button's onClick: skips the click that ends a drag. */
    click: (run: () => void) => {
      if (swallowClick.current) {
        swallowClick.current = false;
        return;
      }
      run();
    },
  });

  return { drag, handlers };
}
