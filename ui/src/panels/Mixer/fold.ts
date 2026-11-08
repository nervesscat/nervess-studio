import type { Id, Track } from "../../api/types";
import { descendants } from "../Playlist/groups";

/** The strips shown when some groups are folded: a folded group keeps its own strip and hides every track inside it. */
export function visibleStrips(tracks: readonly Track[], collapsed: readonly Id[]): Track[] {
  const hidden = new Set<Id>();
  for (const g of collapsed) {
    if (tracks.some((t) => t.id === g && t.kind === "group")) for (const id of descendants(tracks, g)) hidden.add(id);
  }
  return tracks.filter((t) => !hidden.has(t.id));
}

/** How many tracks sit directly in a group (shown on its fold button). */
export function memberCount(tracks: readonly Track[], group: Id): number {
  return tracks.filter((t) => t.group === group).length;
}
