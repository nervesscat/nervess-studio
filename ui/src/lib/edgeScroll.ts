// A drag held at the edge of a view scrolls it on, as in any editor; and a view that scrolls under a
// drag (also by the wheel) takes the drag's start along, so what is dragged stays at the pointer.

import { useEffect, useLayoutEffect, useRef } from "react";

/** How near the edge scrolling starts (less in a small view), in px. */
const ZONE = 28;
const ZONE_SHARE = 0.12;
/** How fast it gets, in px a frame: the song is long, the rows are few. */
const FASTEST = 16;
const FASTEST_DOWN = 4;
/** A drag begun at an edge scrolls only once it has gone this far towards it. */
const TOWARDS = 6;

/** Scrolling a frame for a pointer at `at` that was pressed at `from`, in a view from `lo` to `hi`. */
export function edgeSpeed(at: number, from: number, lo: number, hi: number, fastest = FASTEST): number {
  const zone = Math.min(ZONE, (hi - lo) * ZONE_SHARE);
  const deep = at > hi - zone && at > from + TOWARDS ? at - (hi - zone) : at < lo + zone && at < from - TOWARDS ? at - (lo + zone) : 0;
  return Math.max(-fastest, Math.min(fastest, ((deep / zone) * fastest) / 2));
}

/** What of a pointer event a drag reads, kept to go on with when the view has moved under it. */
export type HeldPointer = Pick<React.PointerEvent<HTMLCanvasElement>, "clientX" | "clientY" | "altKey" | "shiftKey" | "ctrlKey" | "metaKey" | "currentTarget">;

interface Options {
  /** The drag under way and the ways it scrolls; null when there is none (or it moves the view itself). */
  drag: () => { key: object; x: boolean; y: boolean } | null;
  /** The view on screen, in client px. */
  box: () => { left: number; top: number; right: number; bottom: number } | null;
  /** Where the view stands, in px, and its zoom (a zoom is not a scroll). */
  at: { x: number; y: number; zoom: number };
  scroll: (dx: number, dy: number) => void;
  /** The view moved by this much: moves the drag's start along. */
  shift: (dx: number, dy: number) => void;
  /** The pointer's last move once more, in the view as it is now. */
  again: (e: HeldPointer) => void;
}

/** Returns what to call with every pointer move of the view. */
export function useEdgeScroll(options: Options): (e: HeldPointer) => void {
  const o = useRef(options);
  o.current = options;
  const held = useRef<{ key: object; from: { x: number; y: number }; e: HeldPointer } | null>(null);
  const frame = useRef(0);

  const speed = () => {
    const d = o.current.drag();
    const b = o.current.box();
    const h = held.current;
    if (!d || !b || !h || h.key !== d.key) return null;
    const x = d.x ? edgeSpeed(h.e.clientX, h.from.x, b.left, b.right) : 0;
    const y = d.y ? edgeSpeed(h.e.clientY, h.from.y, b.top, b.bottom, FASTEST_DOWN) : 0;
    return x || y ? { x, y } : null;
  };
  const step = () => {
    frame.current = 0;
    const v = speed();
    if (!v) return;
    o.current.scroll(v.x, v.y);
    frame.current = requestAnimationFrame(step);
  };
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const was = useRef(options.at);
  const { x, y, zoom } = options.at;
  useLayoutEffect(() => {
    const [dx, dy, same] = [x - was.current.x, y - was.current.y, zoom === was.current.zoom];
    was.current = { x, y, zoom };
    const d = o.current.drag();
    if (!d || !same || (!dx && !dy)) return;
    o.current.shift(dx, dy);
    if (held.current?.key === d.key) o.current.again(held.current.e);
  }, [x, y, zoom]);

  return (e) => {
    const d = o.current.drag();
    if (!d) return void (held.current = null);
    const { clientX, clientY, altKey, shiftKey, ctrlKey, metaKey, currentTarget } = e;
    const from = held.current?.key === d.key ? held.current.from : { x: clientX, y: clientY };
    held.current = { key: d.key, from, e: { clientX, clientY, altKey, shiftKey, ctrlKey, metaKey, currentTarget } };
    if (!frame.current && speed()) frame.current = requestAnimationFrame(step);
  };
}
