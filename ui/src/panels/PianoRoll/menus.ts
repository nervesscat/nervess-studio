// The piano roll's note menu (Shift+right-click). The editor's own actions do the edits, so
// the menu runs exactly what the shortcuts run; `act` is read when an item is picked, after
// the right-clicked note has become the selection.

import { SEPARATOR, tidyEntries, type MenuEntry } from "../../overlays/ContextMenu/menu";
import { FUNCTIONS, type NoteFunction } from "./tools";
import { SELECT_ENTRIES, type SelectEntry } from "./selectBy";
import { GENERATORS, TRANSFORMS, type Transform } from "./transforms";
import { LENGTH_ENTRIES, type LengthOp } from "./lengths";

export interface NoteActions {
  remove: () => void;
  duplicate: () => void;
  copy: () => void;
  cut: () => void;
  paste: () => void;
  selectAll: () => void;
  transpose: (semitones: number) => void;
  quantise: (ends: boolean) => void;
  /** Opens the Quantise or Humanise dialog on the selection (or every note). */
  dialog: (kind: "quantize" | "humanize") => void;
  apply: (fn: NoteFunction) => void;
  velocity: (v: number) => void;
  /** The Time submenu: repeat to fill, insert or remove a grid step (or a bar) at the cursor. */
  time?: (op: TimeOp) => void;
  /** Loops the transport over the selection (or the clip). */
  loop?: () => void;
  /** Selects by a rule (the Select submenu). */
  selectBy?: (entry: SelectEntry) => void;
  /** Runs a music tool on the whole clip (the Transform submenu). */
  transform?: (t: Transform) => void;
  /** Mutes the selection (unmutes it when it is all muted). */
  mute: () => void;
  /** The Length submenu. */
  length?: (op: LengthOp) => void;
}

export type TimeOp = "fill" | "insertStep" | "removeStep" | "insertBar" | "removeBar";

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
    { label: "Select", items: SELECT_ENTRIES.map((e) => ({ label: e.label, run: () => act().selectBy?.(e) })) },
    SEPARATOR,
    !none && { label: "Octave up", keys: "Shift+↑", run: () => act().transpose(12) },
    !none && { label: "Octave down", keys: "Shift+↓", run: () => act().transpose(-12) },
    !none && {
      label: "Velocity",
      items: VELOCITIES.map((v) => ({ label: `${Math.round(v * 100)}%`, run: () => act().velocity(v) })),
    },
    !none && { label: "Mute / Unmute", keys: "Shift+M", run: () => act().mute() },
    { label: none ? "Quantise all" : "Quantise", keys: "Q", run: () => act().quantise(false) },
    {
      label: "Time",
      items: [
        { label: none ? "Repeat the notes to fill the clip" : "Repeat the selection to fill the clip", run: () => act().time?.("fill") },
        SEPARATOR,
        { label: "Insert a grid step at the cursor", run: () => act().time?.("insertStep") },
        { label: "Remove a grid step at the cursor", run: () => act().time?.("removeStep") },
        { label: "Insert a bar at the cursor", run: () => act().time?.("insertBar") },
        { label: "Remove a bar at the cursor", run: () => act().time?.("removeBar") },
      ],
    },
    { label: none ? "Loop the clip" : "Loop the selection", keys: "Ctrl+L", run: () => act().loop?.() },
    { label: "Quantise…", keys: "Alt+Q", run: () => act().dialog("quantize") },
    { label: "Humanise…", keys: "Alt+H", run: () => act().dialog("humanize") },
    { label: "Length", items: LENGTH_ENTRIES.map((e) => ({ label: e.label, run: () => act().length?.(e.op) })) },
    { label: "Functions", items: FUNCTIONS.map((fn) => ({ label: fn, run: () => act().apply(fn) })) },
    {
      label: "Transform clip",
      items: TRANSFORMS.map((g) => ({ label: g.label, items: g.items.map((t) => ({ label: t.label, run: () => act().transform?.(t) })) })),
    },
    {
      label: "Generate (replaces the notes)",
      items: GENERATORS.map((g) => ({ label: g.label, items: g.items.map((t) => ({ label: t.label, run: () => act().transform?.(t) })) })),
    },
    SEPARATOR,
    !none && { label: `Delete ${notes}`, keys: "Del", danger: true, run: () => act().remove() },
  ]);
}
