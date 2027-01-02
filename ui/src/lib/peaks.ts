// Waveform peaks of audio clip sources, fetched once per (source, resolution) and kept for the
// session. Canvas code asks with `peaksFor` while it draws; when a fetch lands, subscribers are
// told so they repaint.

import { api } from "../api/client";
import type { SamplePeaks } from "../api/types";

type Entry = { state: "loading" } | { state: "ready"; peaks: SamplePeaks } | { state: "failed"; error: string };

const entries = new Map<string, Entry>();
const listeners = new Set<() => void>();
let version = 0;

const key = (source: string, perSecond: number) => `${perSecond}\u0000${source}`;

function changed() {
  version++;
  for (const l of listeners) l();
}

function load(source: string, perSecond: number) {
  const k = key(source, perSecond);
  entries.set(k, { state: "loading" });
  api.samplePeaks(source, perSecond).then(
    (peaks) => {
      entries.set(k, { state: "ready", peaks });
      changed();
    },
    (e: unknown) => {
      entries.set(k, { state: "failed", error: e instanceof Error ? e.message : String(e) });
      changed();
    },
  );
}

/**
 * The peaks of `source` at `perSecond` buckets a second if they are here; otherwise starts the
 * fetch (once) and answers with any other resolution already loaded, so a zoom change shows the
 * coarser waveform until the finer one arrives. `"failed"` when the sample cannot be read.
 */
export function peaksFor(source: string, perSecond: number, levels: readonly number[]): SamplePeaks | "failed" | null {
  const e = entries.get(key(source, perSecond));
  if (e?.state === "ready") return e.peaks;
  if (!e) load(source, perSecond);
  for (const l of levels) {
    const other = entries.get(key(source, l));
    if (other?.state === "ready") return other.peaks;
  }
  return e?.state === "failed" ? "failed" : null;
}

/** For `useSyncExternalStore`: bumps whenever peaks arrive. */
export const peaksVersion = () => version;
export function subscribePeaks(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** Asks again for what could not be read: the file may be back, or the studio is. */
export function retryPeaks() {
  const failed = [...entries].filter(([, e]) => e.state === "failed");
  for (const [k] of failed) entries.delete(k);
  if (failed.length) changed();
}

/** What a clip shows in place of its waveform when its file cannot be read. */
export const missingFile = (source: string) => `File missing: ${source.split(/[\\/]/).pop()}`;

/** Forgets everything (a sample was replaced on disk, or tests). */
export function clearPeaks() {
  entries.clear();
  changed();
}
