import { useEffect, useRef, useState } from "react";
import type { ParamInfo } from "../api/types";

/** Keyboard and wheel steps commit once they settle, like a knob's. */
const SETTLE_MS = 300;

/**
 * Local values while a handle moves, committed once per gesture: a drag commits on release,
 * keys and wheel after a short pause. Every commit is one `set_params` (one undo step).
 */
export function useParamDrag(value: (p: ParamInfo) => number, setMany: (values: Record<string, number>) => void) {
  const [local, setLocal] = useState<Record<string, number> | null>(null);
  const drag = useRef<{ x: number; y: number; start: Record<string, number> } | null>(null);
  const settle = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const pending = useRef<Record<string, number>>({});
  const clear = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(
    () => () => {
      clearTimeout(settle.current);
      clearTimeout(clear.current);
    },
    [],
  );

  const shown = (p: ParamInfo) => local?.[p.id] ?? value(p);

  const commit = (vals: Record<string, number>) => {
    if (!Object.keys(vals).length) {
      setLocal(null);
      return;
    }
    setMany(vals);
    // Keep showing them until the studio echoes the change.
    clearTimeout(clear.current);
    clear.current = setTimeout(() => setLocal(null), 1200);
  };

  /** Starts a drag of the params `ids` from the pointer event. */
  const begin = (e: React.PointerEvent, params: readonly ParamInfo[]) => {
    if (e.button !== 0) return false;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    // The keys go to the handle that was taken, not to the list or the clip used before it.
    (e.currentTarget as SVGElement).focus?.({ preventScroll: true });
    drag.current = { x: e.clientX, y: e.clientY, start: Object.fromEntries(params.map((p) => [p.id, shown(p)])) };
    return true;
  };

  /** While dragging: `compute(start, dx, dy, fine)` gives the new values. */
  const move = (e: React.PointerEvent, compute: (start: (p: ParamInfo) => number, dx: number, dy: number, fine: boolean) => Record<string, number>) => {
    const d = drag.current;
    if (!d) return;
    const vals = compute((p) => d.start[p.id] ?? value(p), e.clientX - d.x, e.clientY - d.y, e.shiftKey);
    setLocal((l) => ({ ...l, ...vals }));
  };

  const end = (e: React.PointerEvent) => {
    const d = drag.current;
    drag.current = null;
    (e.currentTarget as Element).releasePointerCapture?.(e.pointerId);
    if (!d || !local) return;
    const vals: Record<string, number> = {};
    for (const id of Object.keys(d.start)) if (local[id] !== undefined && local[id] !== d.start[id]) vals[id] = local[id];
    commit(vals);
  };

  const cancel = () => {
    drag.current = null;
    setLocal(null);
  };

  /** A key or wheel step: shown at once, committed when the steps settle. */
  const nudge = (vals: Record<string, number>) => {
    pending.current = { ...pending.current, ...vals };
    setLocal((l) => ({ ...l, ...vals }));
    clearTimeout(settle.current);
    settle.current = setTimeout(() => {
      const v = pending.current;
      pending.current = {};
      commit(v);
    }, SETTLE_MS);
  };

  /** Commit right away (double-click reset). */
  const set = (vals: Record<string, number>) => {
    setLocal((l) => ({ ...l, ...vals }));
    commit(vals);
  };

  return { shown, begin, move, end, cancel, nudge, set, dragging: () => drag.current !== null };
}
