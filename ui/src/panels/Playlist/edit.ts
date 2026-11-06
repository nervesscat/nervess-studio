// Clip edits as commands. Pure.

import type { Clip, Command } from "../../api/types";
import { roundBeats } from "../../lib/time";

/** Whether `at` (song beats) falls strictly inside the clip. */
export const canSplit = (c: Clip, at: number) => at > c.start + 1e-6 && at < c.start + c.length - 1e-6;

/**
 * Splitting a clip at song beat `at`: one `split_clip`, one undo step. The clip keeps the left
 * part; the right part comes back as the created id. Notes go with the part they start in,
 * audio keeps its place in the sample, fades stay at their edges.
 */
export const splitCommand = (c: Clip, at: number): Command => ({ type: "split_clip", clip: c.id, at: roundBeats(at) });
