// What is being written to an agent and not sent yet: one draft, whichever box it is written in
// (the inbox panel or the "Ask the agent" sheet). It outlives the panel, which another workspace
// takes away, and a reload of this tab.

import { useSyncExternalStore } from "react";
import { onAnotherSong } from "./anotherSong";

export interface AskDraft {
  text: string;
  /** The track it is about, as picked in the inbox; -1: any. */
  track: number;
}

const KEY = "nervess.ask.draft";
const listeners = new Set<() => void>();

function stored(): string {
  try {
    return globalThis.sessionStorage?.getItem(KEY) ?? "";
  } catch {
    return "";
  }
}

let draft: AskDraft = { text: stored(), track: -1 };

export const getAskDraft = (): AskDraft => draft;

export function setAskDraft(change: Partial<AskDraft>): void {
  draft = { ...draft, ...change };
  try {
    if (draft.text) globalThis.sessionStorage?.setItem(KEY, draft.text);
    else globalThis.sessionStorage?.removeItem(KEY);
  } catch {
    /* no storage */
  }
  for (const l of listeners) l();
}

// The words stay with the person; the track was the other song's.
onAnotherSong(() => setAskDraft({ track: -1 }));

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

export const useAskDraft = (): AskDraft => useSyncExternalStore(subscribe, getAskDraft);
