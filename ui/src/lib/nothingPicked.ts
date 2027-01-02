// What an edit key says when there is nothing for it to act on, with the nearest thing that can be
// done instead: silence reads as a broken key.

import type { Track } from "../api/types";
import { toast, type ToastAction } from "../overlays/toasts";

export type EditKey = "delete" | "cut" | "copy" | "duplicate" | "paste";

/** The message of `key` in a panel of `what` ("clip", "note"); `instead`: the button beside it. */
export function nothingPicked(key: EditKey, what: "clip" | "note", instead?: ToastAction) {
  toast(key === "paste" ? `No ${what} has been copied yet.` : `No ${what} is selected.`, "info", instead);
}

/** Why a double-click on a track's lane makes no clip there, and what goes there instead; null where it does. */
export function holdsNoNotes(track: Pick<Track, "name" | "kind">): string | null {
  switch (track.kind) {
    case "audio":
      return `“${track.name}” is an audio track: drag a sample onto it, or record.`;
    case "return":
      return `“${track.name}” is a return: no clips go here, tracks reach it through their sends.`;
    case "group":
      return `“${track.name}” is a group: clips go on the tracks in it.`;
    default:
      return null;
  }
}
