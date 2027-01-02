// Notes added past a clip's end, where nothing plays.

import type { Clip, Id, Track } from "../../api/types";

/** The length a clip needs to hold `notes`: the one it has, or up to the bar line after them. */
export function grownLength(notes: readonly { start: number; length: number }[], length: number, bar: number): number {
  // A note that only rings past the end is cut there, as ever: what counts is one that starts past it.
  if (!notes.some((n) => n.start >= length - 1e-6)) return length;
  const end = Math.max(...notes.map((n) => n.start + n.length));
  return Math.max(length, Math.ceil(end / bar - 1e-6) * bar);
}

/** Where the next clip on the clip's track starts (none: Infinity). */
export function nextClipStart(clips: readonly Clip[], clip: { id: Id; track: Track["id"]; start: number }): number {
  return Math.min(Infinity, ...clips.filter((c) => c.track === clip.track && c.id !== clip.id && c.start > clip.start).map((c) => c.start));
}
