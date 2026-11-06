// The audio clip editor's transient markers: the request, the reply as clip-local hits, and
// where they fall on the canvas. Pure.

import type { AudioToolArgs } from "../../api/audioTools";
import type { Beats, Clip, Id } from "../../api/types";
import { beatToX, type View } from "./geometry";

/** A hit, clip-local. */
export interface Hit {
  beat: Beats;
  strength: number;
}

export const DEFAULT_SENSITIVITY = 0.5;

const clamp01 = (v: number) => Math.max(0, Math.min(1, v));

/** The detect_transients arguments (sensitivity clamped to 0..1, rounded to 0.01). */
export function transientRequest(clip: Id, sensitivity: number): AudioToolArgs<"detect_transients"> {
  return { clip, sensitivity: Math.round(clamp01(Number.isFinite(sensitivity) ? sensitivity : DEFAULT_SENSITIVITY) * 100) / 100 };
}

/** A detect_transients reply as clip-local hits (its beats are song beats), inside the clip, in order. */
export function parseHits(reply: unknown, clipStart: Beats, clipLength: Beats): Hit[] {
  const list = (reply as { transients?: unknown } | null)?.transients;
  if (!Array.isArray(list)) return [];
  const out: Hit[] = [];
  for (const t of list) {
    const beat = (t as { beat?: unknown })?.beat;
    if (typeof beat !== "number" || !Number.isFinite(beat)) continue;
    const local = beat - clipStart;
    if (local < 0 || local > clipLength) continue;
    const s = (t as { strength?: unknown }).strength;
    out.push({ beat: local, strength: typeof s === "number" ? clamp01(s) : 1 });
  }
  return out.sort((a, b) => a.beat - b.beat);
}

/** Markers on screen: x (whole px + .5 for a crisp 1px line) and strength, for the hits in view. */
export function markerXs(hits: readonly Hit[], v: View): { x: number; strength: number }[] {
  const out: { x: number; strength: number }[] = [];
  for (const h of hits) {
    const x = Math.round(beatToX(h.beat, v)) + 0.5;
    if (x >= 0 && x <= v.width) out.push({ x, strength: h.strength });
  }
  return out;
}

/** What the hits depend on: when it changes, they are fetched again. */
export const hitsKey = (clip: Pick<Clip, "id" | "start" | "length" | "content">) =>
  JSON.stringify([clip.id, clip.start, clip.length, clip.content]);
