import type { Track } from "../api/types";

/** What deleting a track asks, the same from every menu and key: a group's tracks stay, a track's clips go. */
export function deleteTrackAsk(track: Pick<Track, "name" | "kind">): { text: string; hint: string } {
  if (track.kind === "group") return { text: `Delete group “${track.name}”?`, hint: "Its tracks stay." };
  if (track.kind === "return") return { text: `Delete return “${track.name}”?`, hint: "The sends to it go too." };
  return { text: `Delete track “${track.name}”?`, hint: "Its clips go too." };
}
