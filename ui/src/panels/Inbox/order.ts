import type { InboxRequest } from "../../api/types";

/** Open requests first (oldest first, as agents take them), then handled ones, newest first. */
export function ordered(list: InboxRequest[]): InboxRequest[] {
  const open = list.filter((r) => !r.handled).sort((a, b) => a.id - b.id);
  const done = list.filter((r) => r.handled).sort((a, b) => (b.handled!.at_ms - a.handled!.at_ms) || b.id - a.id);
  return [...open, ...done];
}
