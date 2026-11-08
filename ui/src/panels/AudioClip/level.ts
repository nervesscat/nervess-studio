// The audio clip editor's Level: the target and the request. Pure.

import type { AudioToolArgs } from "../../api/audioTools";
import type { Id } from "../../api/types";

export const DEFAULT_LEVEL_DB = -20;
/** The range the tool takes (dBFS RMS). */
export const MIN_LEVEL_DB = -60;
export const MAX_LEVEL_DB = 0;

/** A target in range, rounded to 0.5 dB (the default when it is not a number). */
export function tidyLevel(db: number): number {
  if (!Number.isFinite(db)) return DEFAULT_LEVEL_DB;
  return Math.round(Math.max(MIN_LEVEL_DB, Math.min(MAX_LEVEL_DB, db)) * 2) / 2;
}

/** The level_clip arguments: the target, the tool's defaults for the rest. */
export function levelRequest(clip: Id, targetDb: number): AudioToolArgs<"level_clip"> {
  return { clip, target_db: tidyLevel(targetDb) };
}
