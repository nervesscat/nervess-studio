// React.memo for components whose parents pass fresh closures every render (onMute={() => ...}).
// Plain memo never skips such a component; memo with function props ignored would keep stale
// closures (a click acting on the project as it was). memoLatest passes each function prop as a
// stable wrapper that calls the latest one, so the component re-renders only when a data prop
// changes, and its handlers still see the newest state.

import { createElement, memo, useRef, type ComponentType } from "react";
import { share } from "../lib/share";

type Fn = (...args: never[]) => unknown;

export function memoLatest<P extends object>(Component: ComponentType<P>, name = Component.displayName ?? Component.name) {
  // Named for the DevTools (and the render-count test), whatever the minifier calls it.
  Component.displayName ??= name;
  const Inner = memo(Component);
  Inner.displayName = name;
  function Latest(props: P) {
    const latest = useRef(props);
    latest.current = props;
    const wrappers = useRef(new Map<string, Fn>());
    const passed = {} as Record<string, unknown>;
    for (const [k, v] of Object.entries(props)) {
      if (typeof v !== "function") {
        passed[k] = v;
        continue;
      }
      let w = wrappers.current.get(k);
      if (!w) {
        w = (...args: never[]) => (latest.current as Record<string, Fn>)[k](...args);
        wrappers.current.set(k, w);
      }
      passed[k] = w;
    }
    return createElement(Inner as ComponentType<Record<string, unknown>>, passed);
  }
  Latest.displayName = `Latest(${name})`;
  return Latest;
}

/** `value`, or the previous render's when they are deep-equal (see lib/share): a stable prop. */
export function useShared<T>(value: T): T {
  const prev = useRef(value);
  prev.current = share(prev.current, value);
  return prev.current;
}
