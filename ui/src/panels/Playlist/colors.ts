// Colour by type: one colour per kind of track, so a big arrangement reads at a glance. Pure.

import type { Command, Track } from "../../api/types";

/** The colour each family of track gets. */
export const TYPE_COLORS = {
  drums: "#d0563b",
  bass: "#e0a030",
  keys: "#c9c36a",
  pad: "#b07cd8",
  lead: "#7bc47f",
  audio: "#4ea1d3",
  return: "#56c2b5",
  group: "#8a8f98",
} as const;

export type TrackFamily = keyof typeof TYPE_COLORS;

const has = (s: string, words: string[]) => words.some((w) => s.includes(w));

/** What a track is, from its kind, its instrument and its name. */
export function familyOf(t: Track): TrackFamily {
  if (t.kind === "group") return "group";
  if (t.kind === "return") return "return";
  if (t.kind === "audio") return has(t.name.toLowerCase(), ["drum", "kick", "snare", "hat", "perc", "loop"]) ? "drums" : "audio";
  const what = `${t.instrument?.kind ?? ""} ${t.name}`.toLowerCase();
  if (has(what, ["drum", "kick", "snare", "hat", "perc", "808", "909", "kit"])) return "drums";
  if (has(what, ["bass", "sub"])) return "bass";
  if (has(what, ["pad", "string", "choir", "organ", "ambient"])) return "pad";
  if (has(what, ["piano", "keys", "rhodes", "clav", "chord"])) return "keys";
  return "lead";
}

/** The commands that colour every track by its family; tracks already right are left alone. */
export function colorByType(tracks: Track[]): Command[] {
  return tracks.flatMap((t): Command[] => {
    const color = TYPE_COLORS[familyOf(t)];
    return t.color.toLowerCase() === color ? [] : [{ type: "set_track_color", track: t.id, color }];
  });
}
