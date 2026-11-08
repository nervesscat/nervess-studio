// Taste events: non-edits that say something about the human's taste (auditioning a note,
// stepping through presets, soloing to listen). Logged by the studio, never undoable.
// Fire-and-forget: never blocks the UI, errors are swallowed.

import { postEvent } from "../api/client";

/** Logs `what` with `detail` through POST /api/event. */
export function noteEvent(what: string, detail: Record<string, unknown> = {}): void {
  postEvent(what, detail);
}

const last = new Map<string, number>();

/** Like `noteEvent`, at most once per `ms` for the same `key`. */
export function noteEventThrottled(key: string, ms: number, what: string, detail: Record<string, unknown> = {}): void {
  const now = Date.now();
  if (now - (last.get(key) ?? -Infinity) < ms) return;
  last.set(key, now);
  noteEvent(what, detail);
}
