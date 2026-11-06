// Pure helpers for the action log's navigation: the keyboard cursor, "undo back to here" and
// relative timestamps.

import type { ActionEntry } from "../../api/types";
import { undoStack } from "../../overlays/UndoHistory/history";

/** The cursor after a navigation key, or null when the key is not one the list handles. */
export function moveCursor(key: string, cursor: number, length: number, page = 10): number | null {
  if (length <= 0) return null;
  const at = Math.min(Math.max(cursor, -1), length - 1);
  const clamp = (i: number) => Math.min(Math.max(i, 0), length - 1);
  switch (key) {
    case "ArrowDown":
      return clamp(at + 1);
    case "ArrowUp":
      return clamp(at < 0 ? 0 : at - 1);
    case "PageDown":
      return clamp(at + page);
    case "PageUp":
      return clamp(at - page);
    case "Home":
      return 0;
    case "End":
      return length - 1;
    default:
      return null;
  }
}

/** Where each applied command sits in the undo stack the log replays to. */
export interface UndoIndex {
  /** Steps applied now. */
  position: number;
  /** Command seq → index of its step in the applied steps. */
  stepOf: Map<number, number>;
}

export function undoIndex(log: readonly ActionEntry[]): UndoIndex {
  const stack = undoStack(log);
  const stepOf = new Map<number, number>();
  stack.done.forEach((s, i) => s.entries.forEach((e) => stepOf.set(e.seq, i)));
  return { position: stack.position, stepOf };
}

/**
 * How many undos take the session back to just before the earliest of `entries`. 0 when none
 * of them is an applied step (already undone, rejected, an event, or older than the history
 * the log covers).
 */
export function undosBefore(index: UndoIndex, entries: readonly ActionEntry[]): number {
  let first = Infinity;
  for (const e of entries) {
    const i = index.stepOf.get(e.seq);
    if (i !== undefined && i < first) first = i;
  }
  return first === Infinity ? 0 : index.position - first;
}

/** "now", "12s", "5m", "3h", "2d" before `now`. */
export function relTime(ms: number, now: number): string {
  const s = Math.max(0, Math.floor((now - ms) / 1000));
  if (s < 5) return "now";
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h}h`;
  return `${Math.floor(h / 24)}d`;
}
