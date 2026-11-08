// Structural sharing for the project as the socket delivers it. Every `{type:"project"}` message
// is a fresh JSON parse, so without this every track, clip and device is a new object after any
// edit and every panel re-renders all of it. `share` keeps the previous objects wherever the
// new ones are equal, so a volume change makes one track (and the arrays above it) new and
// leaves the rest as they were: memoized rows and strips skip their render.

const isPlain = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v) && Object.getPrototypeOf(v) === Object.prototype;

/**
 * `next`, with every part that deep-equals the same part of `prev` replaced by `prev`'s. Plain
 * JSON values only (objects, arrays, primitives); anything else is taken from `next`.
 */
export function share<T>(prev: unknown, next: T): T {
  if (Object.is(prev, next)) return prev as T;
  if (Array.isArray(prev) && Array.isArray(next)) {
    let same = prev.length === next.length;
    const out = new Array(next.length);
    for (let i = 0; i < next.length; i++) {
      const v = i < prev.length ? share(prev[i], next[i]) : next[i];
      out[i] = v;
      if (same && v !== prev[i]) same = false;
    }
    return (same ? prev : out) as T;
  }
  if (isPlain(prev) && isPlain(next)) {
    const keys = Object.keys(next);
    let same = keys.length === Object.keys(prev).length;
    const out: Record<string, unknown> = {};
    for (const k of keys) {
      const had = Object.prototype.hasOwnProperty.call(prev, k);
      const v = had ? share(prev[k], next[k]) : next[k];
      out[k] = v;
      if (same && (!had || v !== prev[k])) same = false;
    }
    return (same ? prev : out) as T;
  }
  return next;
}
