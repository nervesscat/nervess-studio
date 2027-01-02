// A search or a filter of a side panel, kept while the panel is away: another workspace, a folded
// side or the browser's next tab takes it off the page, and what was being looked for is there when
// it comes back. It is this tab's alone, and lasts over a reload.

import { useEffect, useState, type Dispatch, type SetStateAction } from "react";

const PREFIX = "nervess.kept.";

// Sets go in as lists; what JSON leaves out (undefined) comes back as that.
const pack = (v: unknown) => JSON.stringify({ v: v instanceof Set ? { set: [...v] } : v });
const unpack = (s: string): unknown => {
  const { v } = JSON.parse(s) as { v?: unknown };
  const set = (v as { set?: unknown[] } | null | undefined)?.set;
  return Array.isArray(set) ? new Set(set) : v;
};

export function readKept<T>(key: string, initial: T): T {
  try {
    const s = globalThis.sessionStorage?.getItem(PREFIX + key);
    return s ? (unpack(s) as T) : initial;
  } catch {
    return initial;
  }
}

export function writeKept<T>(key: string, value: T, initial: T): void {
  try {
    const s = pack(value);
    if (s === pack(initial)) globalThis.sessionStorage?.removeItem(PREFIX + key);
    else globalThis.sessionStorage?.setItem(PREFIX + key, s);
  } catch {
    /* no storage: it lasts as long as the panel */
  }
}

/** `useState` whose value waits for the panel's return. `key` names it in the whole studio. */
export function useKept<T>(key: string, initial: T): [T, Dispatch<SetStateAction<T>>] {
  const [first] = useState(initial);
  const [value, set] = useState<T>(() => readKept(key, initial));
  useEffect(() => writeKept(key, value, first), [key, value, first]);
  return [value, set];
}
