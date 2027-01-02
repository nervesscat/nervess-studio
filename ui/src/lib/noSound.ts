// Why nothing is heard, in one wording wherever the output is named.

import type { AudioInfo } from "../api/types";

/** Started without sound on purpose (`--no-audio`): nothing is wrong (studio-server, `transport.rs`). */
export const startedSilent = (a: Pick<AudioInfo, "device" | "fallback">) => a.device === null && a.fallback === "silent output asked for";

/** "No sound: no such device". Null while there is an output. */
export function noSound(a: Pick<AudioInfo, "device" | "fallback">): string | null {
  if (a.device !== null) return null;
  return startedSilent(a) ? "No sound: the studio was started without it" : `No sound: ${a.fallback ?? "no output device"}`;
}
