// The arranger lane: the song's sections (each marker to the next) as blocks that can be dragged
// into a new order, duplicated, renamed and deleted, all with the time edits the core already has
// (move_time, duplicate_time, remove_time). Pure, no DOM.

import type { Command, Marker } from "../../api/types";

export interface Section {
  marker: Marker;
  start: number;
  end: number;
  /** False for a last section with nothing after its marker: it shows, but cannot be edited. */
  editable: boolean;
}

/** Height of the arranger lane under the ruler. */
export const ARRANGER_H = 18;

/**
 * The sections in time order: from each marker to the next; the last runs to `songEnd` (shown at
 * least `minLast` long, so an empty last section can still be seen and renamed).
 */
export function sections(markers: readonly Marker[], songEnd: number, minLast: number): Section[] {
  const sorted = [...markers].sort((a, b) => a.beat - b.beat);
  return sorted.map((m, i) => {
    const next = sorted[i + 1];
    if (next) return { marker: m, start: m.beat, end: next.beat, editable: next.beat > m.beat };
    const end = Math.max(songEnd, m.beat);
    return { marker: m, start: m.beat, end: end > m.beat ? end : m.beat + minLast, editable: end > m.beat };
  });
}

/** Where a section can be dropped: the start of every section, and the end of the last. */
export function slots(secs: readonly Section[]): number[] {
  if (!secs.length) return [];
  return [...secs.map((s) => s.start), secs[secs.length - 1].end];
}

/** The slot nearest to `beat`. */
export function nearestSlot(secs: readonly Section[], beat: number): number {
  const all = slots(secs);
  let best = 0;
  for (let k = 1; k < all.length; k++) if (Math.abs(all[k] - beat) < Math.abs(all[best] - beat)) best = k;
  return best;
}

/** The command that moves section `i` to slot `k`, or null when that leaves it where it is. */
export function moveCommand(secs: readonly Section[], i: number, k: number): Command | null {
  const s = secs[i];
  if (!s?.editable || k === i || k === i + 1 || k < 0 || k > secs.length) return null;
  return { type: "move_time", start: s.start, end: s.end, to: slots(secs)[k] };
}

export const duplicateCommand = (s: Section): Command | null =>
  s.editable ? { type: "duplicate_time", start: s.start, end: s.end } : null;

/**
 * An empty section as long as `s`, before or after it, with its own marker: time is opened there
 * (everything later moves on) and the marker added at the gap's start. One batch.
 */
export function insertCommands(s: Section, where: "before" | "after", name: string): Command[] {
  const at = where === "before" ? s.start : s.end;
  return [
    { type: "insert_time", at, length: s.end - s.start },
    { type: "add_marker", beat: at, name, color: null },
  ];
}

export const deleteCommand = (s: Section): Command | null =>
  s.editable ? { type: "remove_time", start: s.start, end: s.end } : null;

/** The order the sections would have after moving section `i` to slot `k` (a drag preview). */
export function reordered<T>(items: readonly T[], i: number, k: number): T[] {
  if (k === i || k === i + 1) return [...items];
  const out = items.filter((_, j) => j !== i);
  out.splice(k > i ? k - 1 : k, 0, items[i]);
  return out;
}
