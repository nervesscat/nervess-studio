// Clip edits built from several commands (the model has no split). Pure.

import type { Clip, Command, NoteSpec } from "../../api/types";
import { roundBeats } from "../../lib/time";

const spec = (n: { pitch: number; start: number; length: number; velocity: number }): NoteSpec => ({
  pitch: n.pitch,
  start: roundBeats(n.start),
  length: roundBeats(n.length),
  velocity: n.velocity,
});

/** Whether `at` (song beats) falls strictly inside the clip. */
export const canSplit = (c: Clip, at: number) => at > c.start + 1e-6 && at < c.start + c.length - 1e-6;

/**
 * Splitting a clip at song beat `at`, as two steps: first duplicate the clip to `at` (the copy's
 * id comes back), then `second(copyId)` trims both halves: the left keeps the notes that start
 * before the cut (shortened to it), the right the ones from the cut on, moved to its start.
 * Audio clips only change length (the copy plays from its start; no offset command yet).
 */
export function splitPlan(c: Clip, at: number): { first: Command; second: (copy: number) => Command[] } {
  const cut = roundBeats(at - c.start);
  const first: Command = { type: "duplicate_clip", clip: c.id, start: roundBeats(at) };
  const second = (copy: number): Command[] => {
    const cmds: Command[] = [
      { type: "resize_clip", clip: c.id, length: cut },
      { type: "resize_clip", clip: copy, length: roundBeats(c.length - cut) },
    ];
    if (c.content.type === "midi") {
      const notes = c.content.notes;
      const left = notes.filter((n) => n.start < cut).map((n) => spec({ ...n, length: Math.min(n.length, cut - n.start) }));
      const right = notes.filter((n) => n.start >= cut).map((n) => spec({ ...n, start: n.start - cut }));
      cmds.push({ type: "set_notes", clip: c.id, notes: left }, { type: "set_notes", clip: copy, notes: right });
    }
    return cmds;
  };
  return { first, second };
}
