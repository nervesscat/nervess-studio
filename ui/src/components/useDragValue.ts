// The gesture behind knobs and faders: vertical drag (Shift = fine), wheel and arrow keys,
// double-click to default. While a gesture runs (and briefly after it commits) the widget
// shows its local value, so it does not jump back while the studio round-trip happens.
// `onChange` fires on every step for live display; `onCommit` once per gesture.

import { useCallback, useEffect, useRef, useState } from "react";
import { clamp } from "./scale";
import { wheelTurnOn } from "./wheel";

export interface DragValueOptions {
  value: number;
  toNorm: (value: number) => number;
  fromNorm: (norm: number) => number;
  defaultValue: number;
  onChange?: (value: number) => void;
  onCommit: (value: number) => void;
  /** Pixels of vertical drag for the full range. */
  range?: number;
  /** Normalised step per wheel notch or arrow key (Shift divides it by ten). */
  step?: number;
  disabled?: boolean;
}

/** How long after a wheel / key burst the value commits. */
const SETTLE_MS = 250;
/** How long a committed local value is kept if the studio never echoes a change. */
const HOLD_MS = 1500;

export function useDragValue(o: DragValueOptions) {
  const opts = useRef(o);
  opts.current = o;
  const [local, setLocal] = useState<number | null>(null);
  const [active, setActive] = useState(false);
  const drag = useRef<{ y: number; norm: number; moved: boolean } | null>(null);
  const settle = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const hold = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const pending = useRef<number | null>(null);

  // A new value from the studio ends the local hold.
  useEffect(() => {
    if (!drag.current && pending.current === null) setLocal(null);
  }, [o.value]);
  useEffect(
    () => () => {
      // Gone before a wheel or key burst settled: what was set still counts.
      if (pending.current !== null) opts.current.onCommit(pending.current);
      clearTimeout(settle.current);
      clearTimeout(hold.current);
    },
    [],
  );

  const shown = local ?? o.value;
  const shownRef = useRef(shown);
  shownRef.current = shown;

  const show = useCallback((v: number) => {
    setLocal(v);
    opts.current.onChange?.(v);
  }, []);

  const commit = useCallback((v: number) => {
    pending.current = null;
    opts.current.onCommit(v);
    clearTimeout(hold.current);
    hold.current = setTimeout(() => setLocal(null), HOLD_MS);
  }, []);

  /** Wheel and keys: step now, commit once the burst settles. */
  const nudge = useCallback(
    (dir: number, fine: boolean) => {
      const p = opts.current;
      if (p.disabled) return;
      const step = (p.step ?? 0.01) * (fine ? 0.1 : 1);
      const v = p.fromNorm(clamp(p.toNorm(pending.current ?? shownRef.current) + dir * step, 0, 1));
      pending.current = v;
      show(v);
      clearTimeout(settle.current);
      settle.current = setTimeout(() => pending.current !== null && commit(pending.current), SETTLE_MS);
    },
    [show, commit],
  );

  // Wheel needs a non-passive listener to keep the page from scrolling.
  const [el, setEl] = useState<Element | null>(null);
  useEffect(() => {
    if (!el) return;
    const onWheel = (e: Event) => {
      const w = e as WheelEvent;
      const turn = wheelTurnOn(el, w);
      if (w.ctrlKey || !turn) return;
      w.preventDefault();
      nudge(turn, w.shiftKey);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [el, nudge]);

  const bind = {
    ref: setEl,
    onPointerDown: (e: React.PointerEvent) => {
      if (o.disabled || e.button !== 0) return;
      e.preventDefault();
      (e.currentTarget as Element).setPointerCapture(e.pointerId);
      drag.current = { y: e.clientY, norm: o.toNorm(shown), moved: false };
      setActive(true);
    },
    onPointerMove: (e: React.PointerEvent) => {
      const d = drag.current;
      if (!d) return;
      const dy = d.y - e.clientY;
      if (dy === 0) return;
      d.y = e.clientY;
      d.norm = clamp(d.norm + (dy / (o.range ?? 200)) * (e.shiftKey ? 0.1 : 1), 0, 1);
      d.moved = true;
      show(o.fromNorm(d.norm));
    },
    onPointerUp: (e: React.PointerEvent) => {
      const d = drag.current;
      if (!d) return;
      drag.current = null;
      setActive(false);
      (e.currentTarget as Element).releasePointerCapture?.(e.pointerId);
      if (d.moved) commit(o.fromNorm(d.norm));
    },
    onPointerCancel: () => {
      if (!drag.current) return;
      drag.current = null;
      setActive(false);
      setLocal(null);
      o.onChange?.(o.value);
    },
    onDoubleClick: () => {
      if (o.disabled) return;
      show(o.defaultValue);
      commit(o.defaultValue);
    },
    onKeyDown: (e: React.KeyboardEvent) => {
      const dir = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
      if (dir === undefined) return;
      e.preventDefault();
      e.stopPropagation();
      nudge(dir, e.shiftKey);
    },
  };

  return { shown, active, bind };
}
