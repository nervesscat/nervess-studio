// What an edit key says when there is nothing for it to act on, with the nearest thing that can be
// done instead: silence reads as a broken key.

import { toast, type ToastAction } from "../overlays/toasts";

export type EditKey = "delete" | "cut" | "copy" | "duplicate" | "paste";

/** The message of `key` in a panel of `what` ("clip", "note"); `instead`: the button beside it. */
export function nothingPicked(key: EditKey, what: "clip" | "note", instead?: ToastAction) {
  toast(key === "paste" ? `No ${what} has been copied yet.` : `No ${what} is selected.`, "info", instead);
}
