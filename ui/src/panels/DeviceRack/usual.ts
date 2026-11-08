// "Where you usually leave it": per device kind, the value each param settles on in the
// human's kept devices (the taste profile's `settled` median). Knobs draw it as a tick.
// The profile replays the whole log, so it is fetched at most every REFRESH_MS, shared by
// every card.

import { useEffect, useState } from "react";
import { fetchTaste, type DeviceTaste } from "../ActionLog/taste";
import { useStudio } from "../../store";

const REFRESH_MS = 30_000;
/** A settled value needs at least this many kept devices behind it to count as a habit. */
export const MIN_SAMPLES = 2;

/** Param id → usual value, for the params with enough samples. */
export function usualValues(t: DeviceTaste | undefined): Record<string, number> {
  const out: Record<string, number> = {};
  for (const [id, p] of Object.entries(t?.params ?? {})) {
    const s = p.settled;
    if (s && s.count >= MIN_SAMPLES && Number.isFinite(s.median)) out[id] = s.median;
  }
  return out;
}

let cache: { at: number; byKind: Map<string, DeviceTaste> } | null = null;
/** usualValues per kind for the current cache, so a card gets the same object every render. */
let values = new Map<string, Record<string, number>>();
const NONE: Record<string, number> = {};
let inflight: Promise<void> | null = null;
const listeners = new Set<() => void>();

function refresh(force = false) {
  if (inflight || (!force && cache && Date.now() - cache.at < REFRESH_MS)) return;
  inflight = fetchTaste(0)
    .then((t) => {
      cache = { at: Date.now(), byKind: new Map(t.profile.devices.map((d) => [d.kind, d])) };
      values = new Map();
      listeners.forEach((l) => l());
    })
    .catch(() => {
      cache = { at: Date.now(), byKind: cache?.byKind ?? new Map() };
    })
    .finally(() => {
      inflight = null;
    });
}

/** The usual values for a device kind (empty until the profile arrives or without habits). */
export function useUsual(kind: string): Record<string, number> {
  const [, tick] = useState(0);
  useEffect(() => {
    const l = () => tick((n) => n + 1);
    listeners.add(l);
    refresh();
    // Every edit may be due a refresh, but must not re-render the card: watch the revision
    // outside React. The card renders again only when the profile really arrives.
    const off = useStudio.subscribe((s, prev) => {
      if (s.project?.revision !== prev.project?.revision) refresh();
    });
    return () => {
      listeners.delete(l);
      off();
    };
  }, []);
  const t = cache?.byKind.get(kind);
  if (!t) return NONE;
  let v = values.get(kind);
  if (!v) values.set(kind, (v = usualValues(t)));
  return v;
}
