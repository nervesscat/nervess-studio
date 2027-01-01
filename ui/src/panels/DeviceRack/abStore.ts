// A/B compare slots per device, shared by the rack's device cards and the mixer's insert slots.
// UI state only, never in the project: it lasts until the page reloads or another song opens.

import { useSyncExternalStore } from "react";
import type { Id } from "../../api/types";
import { onAnotherSong } from "../../lib/anotherSong";
import { emptyAb, type AbState } from "./helpers";

const slots = new Map<Id, AbState>();
const listeners = new Set<() => void>();
const EMPTY = emptyAb();

onAnotherSong(() => {
  slots.clear();
  for (const l of listeners) l();
});

export function getAb(device: Id): AbState {
  return slots.get(device) ?? EMPTY;
}

export function setAb(device: Id, ab: AbState): void {
  slots.set(device, ab);
  for (const l of listeners) l();
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** A device's A/B state, re-rendering when the rack or the mixer switches it. */
export function useAb(device: Id): AbState {
  return useSyncExternalStore(subscribe, () => getAb(device));
}
