// Warped audio clips: the map between clip beats and sample seconds, mirroring
// `studio_core::warp::WarpMap` (crates/studio-core/src/warp.rs). Pure, no DOM.
//
// - no markers: clip beat 0 is `offset_seconds` into the sample, which runs at its original tempo;
// - one marker: that moment sits on its beat, original tempo around it;
// - two or more: piecewise linear between markers, the outer segments extended.

import type { ClipContent, Warp, WarpMarker, WarpMode } from "../api/types";

/** Smallest gap kept between neighbouring markers (as the model keeps it). */
export const MARKER_GAP_BEATS = 1 / 64;

export const WARP_MODES: readonly WarpMode[] = ["tonal", "beats", "repitch"];

export const PLAIN_WARP: Warp = {
  enabled: false,
  mode: "tonal",
  transpose: 0,
  cents: 0,
  preserve_formants: false,
};

type Audio = Extract<ClipContent, { type: "audio" }>;

/** An audio clip's warp, the plain one when it has none. */
export const warpOf = (c: Audio): Warp => c.warp ?? PLAIN_WARP;

export interface WarpMap {
  beatAt(sampleSeconds: number): number;
  secondsAt(beat: number): number;
  /** Beats per sample second at clip beat `beat`. */
  speedAt(beat: number): number;
}

/** The map of a clip whose offset is `offsetSeconds`; `fallbackBpm` for an unknown tempo. */
export function warpMap(warp: Warp, offsetSeconds: number, fallbackBpm: number, markers?: readonly WarpMarker[]): WarpMap {
  const m = markers ?? warp.markers ?? [];
  const bpm = Math.max(1, warp.original_bpm && warp.original_bpm > 0 ? warp.original_bpm : fallbackBpm);
  const bps = bpm / 60;
  const slope = (i: number) => {
    const ds = m[i + 1].sample_seconds - m[i].sample_seconds;
    return ds > 1e-12 ? (m[i + 1].beat - m[i].beat) / ds : bps;
  };
  // Index of the segment holding a value (outer ones extended), by `key`.
  const segment = (v: number, key: (x: WarpMarker) => number) => {
    let i = 0;
    while (i < m.length && key(m[i]) <= v) i++;
    return Math.min(Math.max(i, 1), m.length - 1) - 1;
  };
  return {
    beatAt(s) {
      if (m.length === 0) return (s - offsetSeconds) * bps;
      if (m.length === 1) return m[0].beat + (s - m[0].sample_seconds) * bps;
      const i = segment(s, (x) => x.sample_seconds);
      return m[i].beat + (s - m[i].sample_seconds) * slope(i);
    },
    secondsAt(b) {
      if (m.length === 0) return offsetSeconds + b / bps;
      if (m.length === 1) return m[0].sample_seconds + (b - m[0].beat) / bps;
      const i = segment(b, (x) => x.beat);
      return m[i].sample_seconds + (b - m[i].beat) / slope(i);
    },
    speedAt(b) {
      return m.length < 2 ? bps : slope(segment(b, (x) => x.beat));
    },
  };
}

/** Rounds clip beat `beat` of a clip at `clipStart` onto the arrangement grid `grid` (0: no snap). */
export function snapClipBeat(beat: number, clipStart: number, grid: number): number {
  if (!(grid > 0)) return beat;
  return Math.round((clipStart + beat) / grid) * grid - clipStart;
}

/** Keeps marker `index` strictly between its neighbours, as the model does. */
export function clampMarkerBeat(markers: readonly WarpMarker[], index: number, beat: number): number {
  const lo = index > 0 ? markers[index - 1].beat + MARKER_GAP_BEATS : -Infinity;
  const hi = index < markers.length - 1 ? markers[index + 1].beat - MARKER_GAP_BEATS : Infinity;
  return Math.min(Math.max(beat, lo), hi);
}

/** The markers with marker `id` moved to `beat` (kept in order), for a drag preview. */
export function withMarkerBeat(markers: readonly WarpMarker[], id: number, beat: number): WarpMarker[] {
  const i = markers.findIndex((m) => m.id === id);
  if (i < 0) return [...markers];
  return markers.map((m, j) => (j === i ? { ...m, beat: clampMarkerBeat(markers, i, beat) } : m));
}

/** The sample's tempo between each marker and the next (bpm), `null` for the last. */
export function segmentBpms(markers: readonly WarpMarker[]): (number | null)[] {
  return markers.map((m, i) => {
    const n = markers[i + 1];
    if (!n) return null;
    const ds = n.sample_seconds - m.sample_seconds;
    return ds > 0 ? ((n.beat - m.beat) / ds) * 60 : null;
  });
}

/** Total pitch change in semitones. */
export const pitchSemitones = (w: Warp) => w.transpose + w.cents / 100;


/**
 * A clip's warp in a few characters for its title strip: "♩96" when it follows the tempo (from
 * that original tempo), "+3st" / "-0.5st" when transposed, both when both; "" for a plain clip.
 */
export function warpBadge(w: Warp | undefined): string {
  if (!w) return "";
  const parts: string[] = [];
  if (w.enabled) parts.push(w.original_bpm ? `♩${Math.round(w.original_bpm * 10) / 10}` : "♩");
  const st = Math.round(pitchSemitones(w) * 100) / 100;
  if (st !== 0) parts.push(`${st > 0 ? "+" : ""}${st}st`);
  return parts.join(" ");
}
