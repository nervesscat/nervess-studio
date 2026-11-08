// The audio clip editor's right-click menus. Items call the editor's own actions, which send
// the same commands as the toolbar.

import type { FadeCurve } from "../../api/types";
import { SEPARATOR, tidyEntries, type MenuEntry } from "../../overlays/ContextMenu/menu";
import { FADE_CURVES, type FadeEdge } from "./geometry";

/** A fade's curve picker, with its current curve checked, and a way to remove the fade. */
export function fadeMenu(edge: FadeEdge, curve: FadeCurve, hasFade: boolean, setCurve: (c: FadeCurve) => void, clear: () => void): MenuEntry[] {
  return tidyEntries([
    ...FADE_CURVES.map((c) => ({ label: `Fade ${edge}: ${c.label}`, checked: c.value === curve, run: () => setCurve(c.value) })),
    SEPARATOR,
    { label: `Remove fade ${edge}`, disabled: !hasFade, danger: true, run: clear },
  ]);
}

export interface ClipState {
  reversed: boolean;
  normalize: boolean;
  removeDc: boolean;
  points: number;
  /** A point is under the pointer. */
  onPoint: boolean;
  canSplit: boolean;
}

export interface ClipActions {
  reverse: (on: boolean) => void;
  normalize: (on: boolean) => void;
  removeDc: (on: boolean) => void;
  resetGain: () => void;
  removePoint: () => void;
  clearEnvelope: () => void;
  split: () => void;
}

/** The menu of the waveform (or of an envelope point). */
export function clipMenu(s: ClipState, act: ClipActions): MenuEntry[] {
  return tidyEntries([
    s.onPoint && { label: "Delete point", keys: "Del", danger: true, run: act.removePoint },
    s.onPoint && SEPARATOR,
    { label: "Reverse", checked: s.reversed, run: () => act.reverse(!s.reversed) },
    { label: "Normalize", checked: s.normalize, run: () => act.normalize(!s.normalize) },
    { label: "Remove DC offset", checked: s.removeDc, run: () => act.removeDc(!s.removeDc) },
    SEPARATOR,
    { label: "Reset clip gain", run: act.resetGain },
    { label: "Clear gain envelope", disabled: s.points === 0, danger: true, run: act.clearEnvelope },
    SEPARATOR,
    { label: "Split at playhead", disabled: !s.canSplit, run: act.split },
  ]);
}
