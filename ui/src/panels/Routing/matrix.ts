import type { Command, Id, Project, Track } from "../../api/types";

/** A row of the matrix: a channel, with how deep it sits in groups (for the folder indent). */
export interface Row {
  track: Track;
  depth: number;
}

/** The matrix columns: where outputs can go (the master, then each group) and where sends go (each return). */
export interface Columns {
  groups: Track[];
  returns: Track[];
}

/** The groups a track sits in, innermost first (stops at a missing or repeated group). */
export function ancestors(p: Project, id: Id): Id[] {
  const out: Id[] = [];
  let cur = p.tracks.find((t) => t.id === id)?.group ?? null;
  while (cur != null && cur !== id && !out.includes(cur)) {
    out.push(cur);
    cur = p.tracks.find((t) => t.id === cur)?.group ?? null;
  }
  return out;
}

export function rows(p: Project): Row[] {
  return p.tracks.map((track) => ({ track, depth: ancestors(p, track.id).length }));
}

export function columns(p: Project): Columns {
  return {
    groups: p.tracks.filter((t) => t.kind === "group"),
    returns: p.tracks.filter((t) => t.kind === "return"),
  };
}

/** Where a track's output goes: its group's id, or null for the master. */
export function outputOf(t: Track): Id | null {
  return t.group ?? null;
}

/** Whether `track` can be put into `group`: returns go straight to the master, and a group cannot go inside itself. */
export function canOutputTo(p: Project, track: Track, group: Id | null): boolean {
  if (group === null) return true;
  if (track.kind === "return" || track.id === group) return false;
  return !ancestors(p, group).includes(track.id);
}

/** Return tracks do not send. */
export function canSend(track: Track): boolean {
  return track.kind !== "return";
}

/** The level a new send starts at. */
export const NEW_SEND_DB = -12;

/** Clicking a send cell: adds the send, or removes the one there; with `flip`, toggles it between pre- and post-fader. */
export function sendClick(track: Track, ret: Id, flip: boolean): Command | null {
  if (!canSend(track)) return null;
  const s = track.sends?.find((x) => x.target === ret);
  if (!s) return { type: "set_send", track: track.id, target: ret, level_db: NEW_SEND_DB, pre_fader: false };
  if (flip) return { type: "set_send", track: track.id, target: ret, level_db: s.level_db, pre_fader: !s.pre_fader };
  return { type: "remove_send", track: track.id, target: ret };
}

/** Clicking an output cell: routes the track there (nothing when it already goes there or cannot). */
export function outputClick(p: Project, track: Track, group: Id | null): Command | null {
  if (outputOf(track) === group || !canOutputTo(p, track, group)) return null;
  return { type: "set_track_group", track: track.id, group };
}

/** The sidechain keys into a channel's effects (`null`: the master's): "Comp ← Kick". */
export function keysInto(p: Project, track: Id | null): string[] {
  const chain = track === null ? p.master.effects : (p.tracks.find((t) => t.id === track)?.bus.effects ?? []);
  return chain
    .filter((d) => d.sidechain != null)
    .map((d) => `${d.name} ← ${p.tracks.find((t) => t.id === d.sidechain)?.name ?? "?"}`);
}
