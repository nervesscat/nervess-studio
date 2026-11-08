// The clip menu's audio tool items: slicing, transients, stripping silence and levelling for an audio clip,
// consolidating, fading and crossfading audio clips, bouncing a track's clips to audio. Pure: each item hands a tool and its
// arguments to `audioTool` (the server runs it as one undo step).

import type { AudioToolArgs, AudioToolName } from "../../api/audioTools";
import type { Clip, Id } from "../../api/types";
import { SEPARATOR, type MenuEntry } from "../../overlays/ContextMenu/menu";

export type RunAudioTool = <T extends AudioToolName>(tool: T, args: AudioToolArgs<T>) => void;

/** The span (beats) of some clips. */
export const spanOf = (clips: Clip[]): { from: number; to: number } => ({
  from: Math.min(...clips.map((c) => c.start)),
  to: Math.max(...clips.map((c) => c.start + c.length)),
});

/** Beats in `ms` milliseconds at `bpm`. */
export const msToBeats = (ms: number, bpm: number) => (ms / 1000) * (bpm / 60);

/** The two clips [left, right] (by start) when they are audio on one track and touch or overlap. */
export function crossfadePair(clips: Clip[]): [Clip, Clip] | null {
  if (clips.length !== 2 || !clips.every((c) => c.content.type === "audio")) return null;
  const [l, r] = [...clips].sort((a, b) => a.start - b.start || a.id - b.id);
  if (l.track !== r.track || l.start + l.length < r.start - 1e-6) return null;
  return [l, r];
}

/** The "Fade selected" choices for some audio clips: short fades (10 ms at `bpm`), 1 beat in / out, none. */
export function fadeItems(ids: Id[], bpm: number, audioTool: RunAudioTool): MenuEntry[] {
  const fade = (f: { fade_in?: number; fade_out?: number }) => () => audioTool("fade_clips", { clips: ids, ...f });
  const short = msToBeats(10, bpm);
  return [
    { label: "Short fades (10 ms)", run: fade({ fade_in: short, fade_out: short }) },
    { label: "Fade in 1 beat", run: fade({ fade_in: 1 }) },
    { label: "Fade out 1 beat", run: fade({ fade_out: 1 }) },
    SEPARATOR,
    { label: "Remove fades", run: fade({ fade_in: 0, fade_out: 0 }) },
  ];
}

/**
 * Items for right-clicking `clip` with `targets` (the selection, or just the clip). Consolidate
 * needs every target to be audio on one track; bounce covers the targets on `clip`'s track;
 * crossfade needs exactly two touching audio clips on one track. `bpm` sizes the short fades.
 */
export function audioToolItems(clip: Clip, targets: Clip[], audioTool: RunAudioTool, bpm = 120): MenuEntry[] {
  const audio = clip.content.type === "audio";
  const all = targets.some((c) => c.id === clip.id) ? targets : [clip];
  const same = all.filter((c) => c.track === clip.track);
  const consolidatable = audio && all.every((c) => c.content.type === "audio" && c.track === clip.track);
  const { from, to } = spanOf(same);
  const audioClips = all.filter((c) => c.content.type === "audio");
  const pair = crossfadePair(all);
  const items: (MenuEntry | false)[] = [
    audio && { label: "Slice at transients", run: () => audioTool("slice_clip", { clip: clip.id }) },
    audio && { label: "Slice to sampler", run: () => audioTool("slice_to_sampler", { clip: clip.id }) },
    audio && { label: "Transients to MIDI", run: () => audioTool("transients_to_midi", { clip: clip.id }) },
    audio && { label: "Strip silence", run: () => audioTool("strip_silence", { clip: clip.id }) },
    audio && { label: "Level clip gain", run: () => audioTool("level_clip", { clip: clip.id }) },
    pair ? { label: "Crossfade", run: () => audioTool("crossfade_clips", { clips: [pair[0].id, pair[1].id] }) } : false,
    audioClips.length > 0 && {
      label: audioClips.length > 1 ? `Fade ${audioClips.length} selected` : "Fade selected",
      items: fadeItems(
        audioClips.map((c) => c.id),
        bpm,
        audioTool,
      ),
    },
    audioClips.length > 0 && {
      label: audioClips.length > 1 ? `Normalize ${audioClips.length} selected` : "Normalize clip gain",
      items: [
        { label: "Peak to -1 dB", run: () => audioTool("normalize_clips", { clips: audioClips.map((c) => c.id), measure: "peak", target_db: -1 }) },
        { label: "Loudness to -18 LUFS", run: () => audioTool("normalize_clips", { clips: audioClips.map((c) => c.id), measure: "lufs", target_db: -18 }) },
        ...(audioClips.length > 1
          ? [
              {
                label: "Together, loudest peak to -1 dB",
                run: () => audioTool("normalize_clips", { clips: audioClips.map((c) => c.id), measure: "peak", target_db: -1, together: true }),
              },
            ]
          : []),
      ],
    },
    consolidatable && {
      label: all.length > 1 ? `Consolidate ${all.length} clips` : "Consolidate",
      run: () => audioTool("consolidate_clips", { clips: all.map((c) => c.id) }),
    },
    {
      label: same.length > 1 ? `Bounce ${same.length} clips to audio` : "Bounce to audio",
      run: () => audioTool("bounce_selection", { track: clip.track, from, to }),
    },
  ];
  return [SEPARATOR, ...items.filter((i): i is MenuEntry => i !== false)];
}
