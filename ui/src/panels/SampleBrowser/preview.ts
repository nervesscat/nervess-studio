// Previewing browser samples: one at a time, through an <audio> element so a tempo-synced loop
// is time-stretched with its pitch kept (`preservesPitch`) or repitched for key sync.

import type { PreviewPlan } from "./model";

type Listener = (playing: string | null) => void;

let el: HTMLAudioElement | null = null;
let playing: string | null = null;
let timer: ReturnType<typeof setTimeout> | null = null;
const listeners = new Set<Listener>();

function emit() {
  for (const l of listeners) l(playing);
}

/** Calls `l` with the playing path (or null) whenever it changes; returns the unsubscribe. */
export function onPreview(l: Listener): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

export const previewing = () => playing;

/** How far the preview is, 0..1 (looping previews wrap), or null when nothing plays. */
export function previewProgress(): number | null {
  if (!el || playing === null || !el.duration || !Number.isFinite(el.duration)) return null;
  return Math.min(1, el.currentTime / el.duration);
}

/** Stops whatever is previewing. */
export function stopPreview() {
  if (timer) clearTimeout(timer);
  timer = null;
  if (el) {
    el.pause();
    el.removeAttribute("src");
  }
  if (playing !== null) {
    playing = null;
    emit();
  }
}

/** Plays `url` (the sample at `path`) as `plan` says, after `delay` seconds (to land on a bar). */
export function preview(path: string, url: string, plan: PreviewPlan, delay = 0, volume = 0.8) {
  stopPreview();
  if (typeof Audio === "undefined") return;
  el ??= new Audio();
  const a = el;
  a.src = url;
  a.loop = plan.loop;
  a.volume = Math.min(1, Math.max(0, volume));
  a.preservesPitch = plan.preservePitch;
  a.playbackRate = plan.rate;
  a.onended = () => {
    if (playing === path) {
      playing = null;
      emit();
    }
  };
  playing = path;
  emit();
  const start = () => {
    timer = null;
    // Some engines reset the rate when the source changes: set it again once it can play.
    a.playbackRate = plan.rate;
    a.play().catch(() => {
      if (playing === path) {
        playing = null;
        emit();
      }
    });
  };
  if (delay > 0.005) timer = setTimeout(start, delay * 1000);
  else start();
}
