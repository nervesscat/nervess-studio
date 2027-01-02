// The audio clip tools (`POST /api/audio-tools/<tool>`): the MCP tools that read sample files
// (transients, slicing, consolidating, bouncing, zero-crossing trims, stripping silence, fades,
// crossfades and levelling a clip's gain), run by the server as the
// human, one undo step each. The body is the tool's arguments; the reply is the tool's result,
// or `{error}` with 422, thrown here as an Error.

import { request as fetch } from "../lib/errors";
import { json } from "./client";
import type { Beats, FadeCurve, Id } from "./types";

/** Transient detection settings: `sensitivity` 0..1 (default 0.5), `min_gap_ms` (default 50). */
export interface TransientSettings {
  sensitivity?: number;
  min_gap_ms?: number;
}

export interface Transient {
  /** Seconds into the clip. */
  at_seconds: number;
  /** Song beat of the hit (not clip-local). */
  beat: Beats;
  /** The beat as "bar.beat". */
  at: string;
  /** 0..1. */
  strength: number;
}

/** Each tool's arguments and reply. */
export interface AudioTools {
  detect_transients: {
    args: { clip: Id } & TransientSettings;
    reply: { clip: Id; transients: Transient[]; count: number };
  };
  slice_clip: {
    args: { clip: Id; grid?: Beats } & TransientSettings;
    reply: { pieces: Id[]; count: number };
  };
  transients_to_midi: {
    args: { clip: Id; track?: Id; instrument?: string; pitch?: number; note_length?: Beats } & TransientSettings;
    reply: { track: Id; clip: Id; notes: number };
  };
  slice_to_sampler: {
    args: { clip: Id; grid?: Beats; name?: string; keep_original?: boolean } & TransientSettings;
    reply: { track: Id; sampler: Id; clip: Id; original_muted: boolean; slices: { note: number; file: string; seconds: number }[] };
  };
  consolidate_clips: {
    args: { clips: Id[]; name?: string } | { track: Id; from: Beats | string; to: Beats | string; name?: string };
    reply: { clip: Id; file: string; source: string };
  };
  bounce_selection: {
    args: { track: Id; from?: Beats | string; to?: Beats | string; effects?: boolean; mute_original?: boolean };
    reply: { track: Id; clip: Id; file: string; source: string; original_muted: boolean };
  };
  trim_audio_clip: {
    args: { clip: Id; start?: Beats | string; end?: Beats | string; snap?: "zero_crossing" | "none"; slip_seconds?: number };
    reply: { clip: Id; start: Beats; length: Beats; offset_seconds: number };
  };
  strip_silence: {
    args: { clip: Id } & StripSilenceSettings;
    /** The parts kept (the clip itself when there was nothing to strip) and how many gaps went. */
    reply: { clips: Id[]; removed: number; note?: string };
  };
  fade_clips: {
    args: ({ clips: Id[] } | { track: Id }) & FadeSettings;
    reply: { clips: Id[] };
  };
  crossfade_clips: {
    args: { clips: [Id, Id]; length?: Beats; curve?: FadeCurve };
    /** `from`..`to` is the overlap (song beats). */
    reply: { left: Id; right: Id; from: Beats; to: Beats; overlap: Beats };
  };
  normalize_clips: {
    args: ({ clips: Id[] } | { track: Id }) & { measure?: "peak" | "rms" | "lufs"; target_db?: number; together?: boolean };
    /** Each clip's measured level (null when silent) and its new clip gain. */
    reply: { measure: string; target_db: number; clips: { clip: Id; level_db: number | null; gain_db: number }[] };
  };
  level_clip: {
    args: { clip: Id } & LevelSettings;
    /** The envelope points drawn and the windows' RMS range (dBFS) before and after. */
    reply: { clip: Id; points: number; level_db_before: [number, number]; level_db_after: [number, number] };
  };
  /** Warping; with `detect` the original tempo is estimated from the audio. */
  warp_clip: {
    args: { clip: Id; warp?: boolean; detect?: boolean; original_bpm?: number };
    reply: { clip: Id; warp: boolean; original_bpm?: number; detected_bpm?: number };
  };
  /** Pins the clip's transients to `grid` (beats) with warp markers. */
  quantize_audio: {
    args: { clip: Id; grid?: Beats; strength?: number; sensitivity?: number };
    reply: { clip: Id; transients: { sample_seconds: number; from_beat: Beats; to_beat: Beats }[] };
  };
}

/** Level clip settings (defaults: -20 dBFS RMS target, 400 ms windows, +6 / -12 dB, -50 dB gate). */
export interface LevelSettings {
  target_db?: number;
  window_ms?: number;
  max_boost_db?: number;
  max_cut_db?: number;
  gate_db?: number;
}

/** Strip silence settings (defaults: -48 dB, 250 ms silence, 20 ms regions, 5 / 50 ms pads, 5 ms fades). */
export interface StripSilenceSettings {
  threshold_db?: number;
  min_silence_ms?: number;
  min_region_ms?: number;
  pre_pad_ms?: number;
  post_pad_ms?: number;
  fade_ms?: number;
}

/** Fade lengths (beats) and curves; what is left out stays as it is. */
export interface FadeSettings {
  fade_in?: Beats;
  fade_out?: Beats;
  curve?: FadeCurve;
  fade_in_curve?: FadeCurve;
  fade_out_curve?: FadeCurve;
}

export type AudioToolName = keyof AudioTools;
export type AudioToolArgs<T extends AudioToolName> = AudioTools[T]["args"];
export type AudioToolReply<T extends AudioToolName> = AudioTools[T]["reply"];

/** Runs one audio tool; rejects with the tool's error message. */
export async function audioTool<T extends AudioToolName>(tool: T, args: AudioToolArgs<T>): Promise<AudioToolReply<T>> {
  const res = await fetch(`/api/audio-tools/${tool}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(args),
  });
  return json<AudioToolReply<T>>(res);
}

/** The clips a tool's reply made, to select afterwards (none for the ones that only read). */
export function madeClips(tool: AudioToolName, reply: unknown): Id[] {
  const r = (reply ?? {}) as Record<string, unknown>;
  if (tool === "slice_clip") return Array.isArray(r.pieces) ? r.pieces.filter((x): x is Id => typeof x === "number") : [];
  if (tool === "strip_silence") return Array.isArray(r.clips) ? r.clips.filter((x): x is Id => typeof x === "number") : [];
  if (tool === "warp_clip" || tool === "quantize_audio" || tool === "detect_transients" || tool === "trim_audio_clip" || tool === "fade_clips" || tool === "crossfade_clips" || tool === "level_clip" || tool === "normalize_clips")
    return [];
  return typeof r.clip === "number" ? [r.clip] : [];
}

const fmtBeats = (b: number) => String(Math.round(b * 1000) / 1000);
const fmtRange = (r: unknown) => {
  if (!Array.isArray(r) || r.length !== 2 || !r.every((x) => typeof x === "number" && Number.isFinite(x))) return "?";
  const [lo, hi] = r.map((x: number) => Math.round(x));
  return `${lo}..${hi} dB`;
};

/** A short success notice for a tool's reply, or null for the ones that only read or trim. */
export function replyNotice(tool: AudioToolName, reply: unknown): string | null {
  const r = (reply ?? {}) as Record<string, unknown>;
  const n = (k: string) => (typeof r[k] === "number" ? (r[k] as number) : Array.isArray(r[k]) ? (r[k] as unknown[]).length : 0);
  const plural = (k: number, w: string) => `${k} ${w}${k === 1 ? "" : "s"}`;
  switch (tool) {
    case "slice_clip":
      return `Sliced into ${plural(n("count"), "piece")}`;
    case "slice_to_sampler":
      return `${plural(n("slices"), "slice")} mapped to a sampler`;
    case "transients_to_midi":
      return `${plural(n("notes"), "note")} from the hits`;
    case "consolidate_clips":
      return "Consolidated into one clip";
    case "bounce_selection":
      return "Bounced to a new audio track";
    case "strip_silence":
      return n("removed") === 0 ? "No silence long enough to strip" : `Kept ${plural(n("clips"), "part")}, removed ${n("removed")}`;
    case "fade_clips":
      return `Fades set on ${plural(n("clips"), "clip")}`;
    case "crossfade_clips":
      return `Crossfade of ${fmtBeats(n("overlap"))} beat${n("overlap") === 1 ? "" : "s"}`;
    case "normalize_clips":
      return `${plural(n("clips"), "clip")} normalised to ${typeof r.target_db === "number" ? r.target_db : "?"} ${r.measure === "lufs" ? "LUFS" : `dB ${r.measure === "rms" ? "RMS" : "peak"}`}`;
    case "level_clip":
      return n("points") === 0
        ? "Nothing loud enough to level"
        : `Levelled: ${plural(n("points"), "point")}, ${fmtRange(r.level_db_before)} → ${fmtRange(r.level_db_after)}`;
    case "warp_clip":
      return typeof r.detected_bpm === "number" ? `Original tempo: ${r.detected_bpm} bpm (detected)` : null;
    case "quantize_audio":
      return `${plural(n("transients"), "hit")} on the grid`;
    default:
      return null;
  }
}
