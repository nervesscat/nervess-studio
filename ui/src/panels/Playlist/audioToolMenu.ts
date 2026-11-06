// The clip menu's audio tool items: slicing and transients for an audio clip, consolidating
// audio clips, bouncing a track's clips to audio. Pure: each item hands a tool and its
// arguments to `audioTool` (the server runs it as one undo step).

import type { AudioToolArgs, AudioToolName } from "../../api/audioTools";
import type { Clip } from "../../api/types";
import { SEPARATOR, type MenuEntry } from "../../overlays/ContextMenu/menu";

export type RunAudioTool = <T extends AudioToolName>(tool: T, args: AudioToolArgs<T>) => void;

/** The span (beats) of some clips. */
export const spanOf = (clips: Clip[]): { from: number; to: number } => ({
  from: Math.min(...clips.map((c) => c.start)),
  to: Math.max(...clips.map((c) => c.start + c.length)),
});

/**
 * Items for right-clicking `clip` with `targets` (the selection, or just the clip). Consolidate
 * needs every target to be audio on one track; bounce covers the targets on `clip`'s track.
 */
export function audioToolItems(clip: Clip, targets: Clip[], audioTool: RunAudioTool): MenuEntry[] {
  const audio = clip.content.type === "audio";
  const all = targets.some((c) => c.id === clip.id) ? targets : [clip];
  const same = all.filter((c) => c.track === clip.track);
  const consolidatable = audio && all.every((c) => c.content.type === "audio" && c.track === clip.track);
  const { from, to } = spanOf(same);
  const items: (MenuEntry | false)[] = [
    audio && { label: "Slice at transients", run: () => audioTool("slice_clip", { clip: clip.id }) },
    audio && { label: "Slice to sampler", run: () => audioTool("slice_to_sampler", { clip: clip.id }) },
    audio && { label: "Transients to MIDI", run: () => audioTool("transients_to_midi", { clip: clip.id }) },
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
