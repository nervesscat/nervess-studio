// The audio clip editor's Strip silence: the threshold and the request. Pure.

import type { AudioToolArgs } from "../../api/audioTools";
import type { Id } from "../../api/types";

export const DEFAULT_THRESHOLD_DB = -48;
/** The range the tool takes (dB). */
export const MIN_THRESHOLD_DB = -144;
export const MAX_THRESHOLD_DB = 0;

/** A threshold in range, rounded to 0.5 dB (the default when it is not a number). */
export function tidyThreshold(db: number): number {
  if (!Number.isFinite(db)) return DEFAULT_THRESHOLD_DB;
  return Math.round(Math.max(MIN_THRESHOLD_DB, Math.min(MAX_THRESHOLD_DB, db)) * 2) / 2;
}

/** The strip_silence arguments: the threshold, the tool's defaults for the rest. */
export function stripRequest(clip: Id, thresholdDb: number): AudioToolArgs<"strip_silence"> {
  return { clip, threshold_db: tidyThreshold(thresholdDb) };
}
