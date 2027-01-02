// The audio clip editor's warp parts: the waveform's pixels through the warp, marker hits and
// drags, the original tempo's ÷2 / ×2, and fitting a clip to its sample. Pure, no DOM.

import type { Clip, Command, WarpMarker } from "../../api/types";
import { snapClipBeat, warpMap, warpOf, withMarkerBeat, type WarpMap } from "../../lib/warp";
import { beatToX, xToBeat, HIT_PX, type View } from "./geometry";

type Audio = Extract<Clip["content"], { type: "audio" }>;

const audio = (clip: Clip): Audio | null => (clip.content.type === "audio" ? clip.content : null);

/** The warp map of a clip that follows the tempo (markers as given, e.g. a drag's preview), else null. */
export function clipWarpMap(clip: Clip, bpm: number, markers?: readonly WarpMarker[]): WarpMap | null {
  const a = audio(clip);
  if (!a) return null;
  const w = warpOf(a);
  return w.enabled ? warpMap(w, a.offset_seconds, bpm, markers) : null;
}

/**
 * For the waveform: the sample second at `px` from the clip's left edge, through the warp (a
 * reversed clip is drawn as before: its warp runs over the file played backwards).
 */
export function warpedSecondsAt(clip: Clip, bpm: number, pxPerBeat: number, markers?: readonly WarpMarker[]): ((px: number) => number) | undefined {
  const a = audio(clip);
  const map = clipWarpMap(clip, bpm, markers);
  if (!a || !map || a.props?.reversed) return undefined;
  return (px) => map.secondsAt(px / pxPerBeat);
}

/** The marker under `x` (nearest within reach), if any. */
export function hitMarker(markers: readonly WarpMarker[], x: number, v: View): WarpMarker | null {
  let best: WarpMarker | null = null;
  let dist = HIT_PX + 1;
  for (const m of markers) {
    const d = Math.abs(beatToX(m.beat, v) - x);
    if (d < dist) {
      dist = d;
      best = m;
    }
  }
  return dist <= HIT_PX ? best : null;
}

/**
 * The markers while marker `id` is dragged from `fromX` to `x`: its beat follows (snapped to
 * `grid` of the arrangement unless `free`), or with `slip` the sound under it slides instead.
 */
export function dragMarkers(
  clip: Clip,
  bpm: number,
  markers: readonly WarpMarker[],
  id: number,
  fromX: number,
  x: number,
  v: View,
  grid: number,
  opts: { slip: boolean; free: boolean; from?: number },
): WarpMarker[] {
  const m = markers.find((k) => k.id === id);
  if (!m) return [...markers];
  if (opts.slip) {
    const map = clipWarpMap(clip, bpm, markers);
    if (!map) return [...markers];
    const s = m.sample_seconds + map.secondsAt(xToBeat(x, v)) - map.secondsAt(xToBeat(fromX, v));
    return markers.map((k) => (k.id === id ? { ...k, sample_seconds: Math.max(0, s) } : k));
  }
  const raw = xToBeat(x, v);
  return withMarkerBeat(markers, id, opts.free ? raw : snapClipBeat(raw, clip.start - (opts.from ?? 0), grid));
}

/** The command that lands a drag (the marker as `dragMarkers` left it). */
export function moveCommand(clip: Clip, before: WarpMarker, after: WarpMarker, slip: boolean): Command {
  return {
    type: "move_warp_marker",
    clip: clip.id,
    marker: before.id,
    beat: after.beat,
    sample_seconds: slip ? after.sample_seconds : null,
  };
}

/**
 * Adding a marker at `x`: it pins the sound playing there (turning warp on first, in the same
 * step, if it was off). Null where the clip plays nothing of its sample.
 */
export function addCommands(clip: Clip, bpm: number, x: number, v: View): Command[] | null {
  const a = audio(clip);
  if (!a) return null;
  const beat = xToBeat(x, v);
  const w = warpOf(a);
  const map = clipWarpMap(clip, bpm) ?? warpMap({ ...w, original_bpm: w.original_bpm ?? bpm }, a.offset_seconds, bpm, w.markers ?? []);
  const s = map.secondsAt(beat);
  if (!(s >= 0) || beat < 0 || beat > clip.length) return null;
  const on: Command[] = w.enabled ? [] : [{ type: "set_audio_warp", clip: clip.id, enabled: true }];
  return [...on, { type: "add_warp_marker", clip: clip.id, sample_seconds: s, beat }];
}

/** The original tempo times `factor` (÷2 / ×2 for a tempo found at double or half time), in 20..999. */
export function scaledBpm(bpm: number, factor: number): number {
  return Math.min(999, Math.max(20, Math.round(bpm * factor * 1000) / 1000));
}

/** The tempo a sample's file name states ("Break 120 BPM"), as the library reads it. */
export function bpmInName(source: string): number | undefined {
  const name = source.split(/[\\/]/).pop() ?? "";
  const m = /(?:^|[^\p{L}\p{N}.])(\d{2,3})[^\p{L}\p{N}]*bpm(?![\p{L}\p{N}])/iu.exec(name);
  const bpm = m ? Number(m[1]) : NaN;
  return bpm >= 40 && bpm <= 300 ? bpm : undefined;
}

/** Whether a clip that is not warped yet plays its sample to the end (within 20 ms). */
export const playsToEnd = (clip: Clip, offset: number, bpm: number, sampleSeconds: number): boolean => offset + (clip.length * 60) / bpm >= sampleSeconds - 0.02;

/** The length (beats) at which a warped clip ends where its `sampleSeconds`-long sample ends. */
export function fitLength(clip: Clip, bpm: number, sampleSeconds: number): number | null {
  const map = clipWarpMap(clip, bpm);
  if (!map) return null;
  const end = map.beatAt(sampleSeconds);
  return Number.isFinite(end) && end > 1e-3 ? Math.round(end * 1000) / 1000 : null;
}
