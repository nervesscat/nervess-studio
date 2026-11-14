// One poll of GET /api/audio for every reader (the transport's CPU gauge, the status bar):
// started by the first subscriber, stopped with the last, skipped while the page is hidden.

import { api } from "./client";
import type { AudioInfo } from "./types";

export const AUDIO_POLL_MS = 1000;

type Listener = (a: AudioInfo | null) => void;
/** A reader that wants every answer, even an unchanged one (its state moves between them). */
type Reader = { fn: Listener; always: boolean };
const listeners = new Set<Reader>();
let timer: ReturnType<typeof setInterval> | undefined;
/** The last answer handed out, and its key: an unchanged one reaches nobody. */
let last: { key: string; shown: AudioInfo | null } | null = null;

/** The load in steps of 5 %: a stopped engine's gauge wanders by a point or two each second. */
export function steadyLoad(load: number): number {
  return Math.round(load * 20) / 20;
}

function publish(a: AudioInfo | null) {
  const shown = a && { ...a, cpu_load: steadyLoad(a.cpu_load) };
  const key = JSON.stringify(shown);
  const changed = last?.key !== key;
  if (changed) last = { key, shown };
  listeners.forEach((r) => (changed || r.always) && r.fn(shown));
}

function poll() {
  if (typeof document !== "undefined" && document.hidden) return;
  api.audio().then(publish, () => publish(null));
}

/**
 * Calls `l` with each changed answer (null when the studio did not answer); returns the unsubscribe.
 * `always` also hands it the unchanged ones, for a reader whose state moves between answers (the
 * gauge's smoothing and its dropout flash).
 */
export function subscribeAudio(l: Listener, every = AUDIO_POLL_MS, always = false): () => void {
  const reader: Reader = { fn: l, always };
  listeners.add(reader);
  // A reader that joins later gets the answer it would have missed.
  if (last) l(last.shown);
  if (listeners.size === 1) {
    poll();
    timer = setInterval(poll, every);
  } else poll();
  return () => {
    listeners.delete(reader);
    if (listeners.size === 0) {
      clearInterval(timer);
      timer = undefined;
    }
  };
}

/** Hands an answer got some other way (a reopen) to every reader. */
export function publishAudio(a: AudioInfo) {
  publish(a);
}
