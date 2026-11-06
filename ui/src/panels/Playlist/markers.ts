// Arrangement markers on the ruler: hit-testing, sections and navigation. Pure, no DOM.

import type { Id, Marker } from "../../api/types";
import { beatToX, type View } from "./geometry";

/** Height of the marker strip at the bottom of the ruler. */
export const MARKER_STRIP = 15;
/** Approximate width of one label character in the ruler's 10px mono font. */
export const MARKER_CHAR_PX = 6;
/** Grab zone left of a marker's line. */
const LEFT_PX = 4;
/** Every flag can be grabbed at least this far right of its line. */
const MIN_FLAG_PX = 12;

/** Palette of colours a marker can cycle through (empty = the theme's marker colour). */
export const MARKER_COLORS = ["", "#e0a030", "#d0563b", "#4ea1d3", "#7bc47f", "#b07cd8", "#e57aa3", "#56c2b5"];

/** The flag's on-screen width: its label, clipped at the next marker, never under MIN_FLAG_PX. */
export function flagWidth(markers: readonly Marker[], i: number, v: View): number {
  const m = markers[i];
  const label = m.name.length * MARKER_CHAR_PX + 10;
  const next = markers[i + 1];
  const room = next ? beatToX(next.beat, v) - beatToX(m.beat, v) - 2 : Infinity;
  return Math.max(MIN_FLAG_PX, Math.min(label, room));
}

/** The marker whose flag is under `x` (the right-most wins where flags touch). */
export function hitMarker(markers: readonly Marker[], x: number, v: View): Marker | null {
  for (let i = markers.length - 1; i >= 0; i--) {
    const x0 = beatToX(markers[i].beat, v);
    if (x >= x0 - LEFT_PX && x <= x0 + flagWidth(markers, i, v)) return markers[i];
  }
  return null;
}

/** The section `beat` falls in: from the last marker at or before it to the next (or `end`). */
export function sectionAt(
  markers: readonly Marker[],
  beat: number,
  end: number,
): { marker: Marker; region: [number, number] } | null {
  let i = -1;
  for (let k = 0; k < markers.length; k++) if (markers[k].beat <= beat + 1e-9) i = k;
  if (i < 0) return null;
  const start = markers[i].beat;
  const stop = markers[i + 1]?.beat ?? Math.max(end, start);
  return stop > start ? { marker: markers[i], region: [start, stop] } : null;
}

/** The marker to jump to from `beat`: the next one after it, or the previous one before it. */
export function neighbourMarker(markers: readonly Marker[], beat: number, dir: 1 | -1): Marker | null {
  const eps = 1e-6;
  if (dir > 0) return markers.find((m) => m.beat > beat + eps) ?? null;
  for (let i = markers.length - 1; i >= 0; i--) if (markers[i].beat < beat - eps) return markers[i];
  return null;
}

/** A marker's next colour in MARKER_COLORS. */
export function nextMarkerColor(color: string): string {
  const i = MARKER_COLORS.indexOf(color);
  return MARKER_COLORS[(i + 1) % MARKER_COLORS.length];
}

/** The markers with one of them at `beat` (a drag preview), still in time order. */
export function withMarkerAt(markers: readonly Marker[], id: Id, beat: number): Marker[] {
  return markers.map((m) => (m.id === id ? { ...m, beat } : m)).sort((a, b) => a.beat - b.beat);
}
