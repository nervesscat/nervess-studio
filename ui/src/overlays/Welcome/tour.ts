// The welcome tour: the stops around the window, each a panel found by its `data-scope`
// attribute (set by the layout), with the layout change that brings it into view. Pure.

import type { Id, Project } from "../../api/types";
import type { UiState } from "../../store";

export interface TourStep {
  id: string;
  title: string;
  body: string;
  /** CSS selector of the element to highlight. */
  target: string;
  /** Layout change that makes the target visible (a view preference, never a project edit). */
  show?: Partial<UiState>;
}

export const TOUR_STEPS: readonly TourStep[] = [
  {
    id: "transport",
    title: "Transport",
    body: "Play and stop (Space), record, loop, the tempo, and the master level at the right.",
    target: '[data-scope="transport"]',
  },
  {
    id: "playlist",
    title: "Playlist",
    body: "The arrangement: one row per track, clips laid out in bars. Double-click a clip to edit its notes.",
    target: '[data-scope="playlist"]',
  },
  {
    id: "pianoroll",
    title: "Piano roll",
    body: "Draw, move and stretch notes of the selected clip; velocity below. F7 opens it.",
    target: '[data-scope="pianoroll"]',
    show: { bottomOpen: true, bottomTab: "pianoroll" },
  },
  {
    id: "mixer",
    title: "Mixer and device rack",
    body: "Faders, pans and sends per track (F9); the device rack (F6) holds the instrument and effects of the selected track.",
    target: '[data-scope="mixer"]',
    show: { bottomOpen: true, bottomTab: "mixer" },
  },
  {
    id: "browser",
    title: "Browser",
    body: "Instruments, effects, presets and samples: drag one onto a track, or double-click. F8 shows or hides it.",
    target: '[data-scope="browser"]',
    show: { browserOpen: true },
  },
  {
    id: "log",
    title: "Agents and the action log",
    body: "Ask a connected AI agent for something at the top. All that you and it do is listed below, and each edit can be undone. F10 shows or hides it.",
    target: '[data-scope="log"]',
    show: { logOpen: true },
  },
];

/** The clip the piano roll's stop opens when none is: the earliest with notes, so there is something to see. */
export function clipToShow(project: Project | null): { selectedClip: Id; selectedClips: Id[]; selectedTrack: Id } | null {
  const c = (project?.clips ?? []).filter((x) => x.content.type === "midi" && x.content.notes.length > 0).sort((a, b) => a.start - b.start)[0];
  return c ? { selectedClip: c.id, selectedClips: [c.id], selectedTrack: c.track } : null;
}

/** The step after (`+1`) or before (`-1`) `index`; null past the last one (the tour ends). */
export function stepTo(index: number, dir: 1 | -1, count = TOUR_STEPS.length): number | null {
  const next = index + dir;
  if (next >= count) return null;
  return Math.max(0, next);
}

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** The highlight around a target: padded, and kept inside the window. */
export function spotlight(r: Box, view: { width: number; height: number }, pad = 4): Box {
  const left = Math.max(0, r.left - pad);
  const top = Math.max(0, r.top - pad);
  const right = Math.min(view.width, r.left + r.width + pad);
  const bottom = Math.min(view.height, r.top + r.height + pad);
  return { left, top, width: Math.max(0, right - left), height: Math.max(0, bottom - top) };
}

/** Where the step's card goes: below the highlight when there is room, else above, else beside it, else inside it. */
export function cardPosition(
  s: Box,
  view: { width: number; height: number },
  card = { width: 320, height: 150 },
  gap = 10,
): { left: number; top: number } {
  const left = Math.min(Math.max(8, s.left), Math.max(8, view.width - card.width - 8));
  if (s.top + s.height + gap + card.height <= view.height) return { left, top: s.top + s.height + gap };
  if (s.top - gap - card.height >= 0) return { left, top: s.top - gap - card.height };
  const top = Math.max(8, s.top + 8);
  if (s.left + s.width + gap + card.width <= view.width) return { left: s.left + s.width + gap, top };
  if (s.left - gap - card.width >= 0) return { left: s.left - gap - card.width, top };
  return { left, top };
}
