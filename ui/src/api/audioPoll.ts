// One poll of GET /api/audio for every reader (the transport's CPU gauge, the status bar):
// started by the first subscriber, stopped with the last, skipped while the page is hidden.

import { api } from "./client";
import type { AudioInfo } from "./types";

export const AUDIO_POLL_MS = 1000;

type Listener = (a: AudioInfo | null) => void;
const listeners = new Set<Listener>();
let timer: ReturnType<typeof setInterval> | undefined;

function poll() {
  if (typeof document !== "undefined" && document.hidden) return;
  api.audio().then(
    (a) => listeners.forEach((l) => l(a)),
    () => listeners.forEach((l) => l(null)),
  );
}

/** Calls `l` with each answer (null when the studio did not answer); returns the unsubscribe. */
export function subscribeAudio(l: Listener, every = AUDIO_POLL_MS): () => void {
  listeners.add(l);
  if (listeners.size === 1) {
    poll();
    timer = setInterval(poll, every);
  } else poll();
  return () => {
    listeners.delete(l);
    if (listeners.size === 0) {
      clearInterval(timer);
      timer = undefined;
    }
  };
}

/** Hands an answer got some other way (a reopen) to every reader. */
export function publishAudio(a: AudioInfo) {
  listeners.forEach((l) => l(a));
}
