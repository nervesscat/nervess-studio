import type { Id, Project } from "../../api/types";

/** Where a channel can send its output: the master (`null`) and every group it may go into. */
export interface OutputChoice {
  id: Id | null;
  name: string;
}

/** The groups a track sits in, innermost first. */
function ancestors(p: Project, id: Id): Id[] {
  const out: Id[] = [];
  let cur = p.tracks.find((t) => t.id === id)?.group ?? null;
  while (cur != null && cur !== id && !out.includes(cur)) {
    out.push(cur);
    cur = p.tracks.find((t) => t.id === cur)?.group ?? null;
  }
  return out;
}

/** The outputs a track can pick: the master, then each group that is not the track itself or inside it. Returns go to the master only. */
export function outputChoices(p: Project, track: Id): OutputChoice[] {
  const t = p.tracks.find((x) => x.id === track);
  const master: OutputChoice = { id: null, name: "Master" };
  if (!t || t.kind === "return") return [master];
  const groups = p.tracks
    .filter((g) => g.kind === "group" && g.id !== track && !ancestors(p, g.id).includes(track))
    .map((g) => ({ id: g.id, name: g.name }));
  return [master, ...groups];
}
