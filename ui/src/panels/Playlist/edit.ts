// Clip edits as commands. Pure.

import type { Clip, Command } from "../../api/types";
import { roundBeats } from "../../lib/time";

/** Whether `at` (song beats) falls strictly inside the clip. */
export const canSplit = (c: Clip, at: number) => at > c.start + 1e-6 && at < c.start + c.length - 1e-6;

/** Splitting a clip at song beat `at`: one command, one undo step; the right part is created. */
export const splitCommand = (c: Clip, at: number): Command => ({ type: "split_clip", clip: c.id, at: roundBeats(at) });
