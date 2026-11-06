// The piano roll's note menu (Shift+right-click). The editor's own actions do the edits, so
// the menu runs exactly what the shortcuts run; `act` is read when an item is picked, after
// the right-clicked note has become the selection.

import { SEPARATOR, tidyEntries, type MenuEntry } from "../../overlays/ContextMenu/menu";
import { FUNCTIONS, type NoteFunction } from "./tools";

export interface NoteActions {
  remove: () => void;
  duplicate: () => void;
  copy: () => void;
  cut: () => void;
  paste: () => void;
  selectAll: () => void;
  transpose: (semitones: number) => void;
  quantise: (ends: boolean) => void;
  apply: (fn: NoteFunction) => void;
  velocity: (v: number) => void;
  /** Loops the transport over the selection (or the clip). */
  loop?: () => void;
}

export const VELOCITIES = [0.25, 0.5, 0.75, 1] as const;

/** `count` notes are selected (0: the menu of the empty grid); `canPaste`: notes are copied. */
export function noteMenu(count: number, canPaste: boolean, act: () => NoteActions): MenuEntry[] {
  const none = count === 0;
  const notes = count === 1 ? "note" : `${count} notes`;
  return tidyEntries([
    !none && { label: "Cut", keys: "Ctrl+X", run: () => act().cut() },
    !none && { label: "Copy", keys: "Ctrl+C", run: () => act().copy() },
    { label: "Paste at the cursor", keys: "Ctrl+V", disabled: !canPaste, run: () => act().paste() },
    !none && { label: "Duplicate", keys: "Ctrl+D", run: () => act().duplicate() },
    none && { label: "Select all", keys: "Ctrl+A", run: () => act().selectAll() },
    SEPARATOR,
    !none && { label: "Octave up", keys: "Shift+↑", run: () => act().transpose(12) },
    !none && { label: "Octave down", keys: "Shift+↓", run: () => act().transpose(-12) },
    !none && {
      label: "Velocity",
      items: VELOCITIES.map((v) => ({ label: `${Math.round(v * 100)}%`, run: () => act().velocity(v) })),
    },
    { label: none ? "Quantise all" : "Quantise", keys: "Q", run: () => act().quantise(false) },
    { label: none ? "Loop the clip" : "Loop the selection", keys: "Ctrl+L", run: () => act().loop?.() },
    { label: "Functions", items: FUNCTIONS.map((fn) => ({ label: fn, run: () => act().apply(fn) })) },
    SEPARATOR,
    !none && { label: `Delete ${notes}`, keys: "Del", danger: true, run: () => act().remove() },
  ]);
}
