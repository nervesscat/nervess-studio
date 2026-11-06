// Replies agents give to inbox requests, for a toast when one arrives. Pure.

import type { InboxRequest } from "../api/types";

/**
 * Requests handled in `next` that were open in `prev`. The first list (`prev` null) announces
 * nothing, so opening the studio does not replay old replies.
 */
export function newlyHandled(prev: readonly InboxRequest[] | null, next: readonly InboxRequest[]): InboxRequest[] {
  if (!prev) return [];
  const open = new Set(prev.filter((r) => !r.handled).map((r) => r.id));
  const known = new Set(prev.map((r) => r.id));
  // A request posted and answered between two polls is new to us too.
  return next.filter((r) => r.handled && (open.has(r.id) || !known.has(r.id)));
}

/** "claude: Added a pad under the chorus" (one line, short). */
export function replyText(r: InboxRequest): string {
  const reply = (r.handled?.reply ?? "").replace(/\s+/g, " ").trim() || "done";
  const line = `${r.handled?.by || "Agent"}: ${reply}`;
  return line.length > 200 ? `${line.slice(0, 199)}…` : line;
}
