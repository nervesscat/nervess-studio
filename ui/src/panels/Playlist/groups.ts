// Track groups (folders) in the playlist: the rows the track list shows, and the commands that
// reordering and grouping turn into. Pure, no DOM.

import type { Command, Id, Track, Vca } from "../../api/types";

export interface TrackRow {
  track: Track;
  /** How many groups it sits in. */
  depth: number;
  /** Tracks directly inside it (groups only). */
  children: number;
}

/** The group a track sits in, if that is a group track in the list. */
function groupOf(t: Track, byId: Map<Id, Track>): Id | null {
  const g = t.group == null ? undefined : byId.get(t.group);
  return g && g.kind === "group" && g.id !== t.id ? g.id : null;
}

/** The groups a track sits in, innermost first. Safe against cycles. */
export function ancestors(tracks: readonly Track[], id: Id): Id[] {
  const byId = new Map(tracks.map((t) => [t.id, t]));
  const out: Id[] = [];
  let cur = byId.get(id);
  while (cur) {
    const g = groupOf(cur, byId);
    if (g == null || g === id || out.includes(g)) break;
    out.push(g);
    cur = byId.get(g);
  }
  return out;
}

/**
 * The track list as rows: each group followed by its tracks (in project order), nested, with
 * the tracks of collapsed groups left out.
 */
export function trackRows(
  tracks: readonly Track[],
  collapsed: ReadonlySet<Id> = new Set(),
): TrackRow[] {
  const byId = new Map(tracks.map((t) => [t.id, t]));
  const kids = new Map<Id | null, Track[]>();
  for (const t of tracks) {
    // A track whose group chain loops back on itself is shown at the top level.
    const g = groupOf(t, byId);
    const key = g != null && !ancestors(tracks, g).includes(t.id) ? g : null;
    if (!kids.has(key)) kids.set(key, []);
    kids.get(key)!.push(t);
  }
  const rows: TrackRow[] = [];
  const walk = (parent: Id | null, depth: number) => {
    for (const t of kids.get(parent) ?? []) {
      rows.push({ track: t, depth, children: kids.get(t.id)?.length ?? 0 });
      if (t.kind === "group" && !collapsed.has(t.id)) walk(t.id, depth + 1);
    }
  };
  walk(null, 0);
  return rows;
}

/** Every track inside a group, at any depth. */
export function descendants(tracks: readonly Track[], group: Id): Id[] {
  return tracks
    .filter((t) => ancestors(tracks, t.id).includes(group))
    .map((t) => t.id);
}

/**
 * Commands for dragging the track at row `from` to row `to`: it takes the place of the track
 * shown there and joins that track's group. Dropped past an open group's header (moving down),
 * it goes into that group as its first track. A group never lands inside itself.
 */
export function reorderCommands(
  tracks: readonly Track[],
  rows: readonly TrackRow[],
  from: number,
  to: number,
): Command[] {
  const moving = rows[from]?.track;
  const target = rows[to]?.track;
  if (!moving || !target || from === to) return [];
  const down = to > from;
  const intoHeader =
    down &&
    target.kind === "group" &&
    rows[to + 1]?.depth === rows[to].depth + 1;
  let group: Id | null = intoHeader ? target.id : (target.group ?? null);
  // Return tracks go straight to the master: they move, but never into a group.
  if (moving.kind === "return") group = null;
  if (
    group != null &&
    (group === moving.id || ancestors(tracks, group).includes(moving.id))
  ) {
    // Would put a group inside itself: stay where the drag started from, group-wise.
    group = moving.group ?? null;
  }
  const out: Command[] = [];
  if ((moving.group ?? null) !== group)
    out.push({ type: "set_track_group", track: moving.id, group });
  const index = tracks.findIndex((t) => t.id === target.id);
  const was = tracks.findIndex((t) => t.id === moving.id);
  if (index !== was) out.push({ type: "move_track", track: moving.id, index });
  return out;
}

/**
 * Commands that dissolve a group: its tracks move up into the group it sat in, then the group
 * track goes. (Removing it alone does the same in the studio; the explicit steps keep the log
 * readable.)
 */
export function ungroupCommands(
  tracks: readonly Track[],
  group: Id,
): Command[] {
  const g = tracks.find((t) => t.id === group);
  if (!g || g.kind !== "group") return [];
  const outer = g.group ?? null;
  return [
    ...tracks
      .filter((t) => t.group === group)
      .map(
        (t): Command => ({
          type: "set_track_group",
          track: t.id,
          group: outer,
        }),
      ),
    { type: "remove_track", track: group },
  ];
}

/**
 * Tracks silent without being muted themselves: a group they sit in or a VCA is muted, or another
 * track is soloed. Soloing a group plays its tracks, soloing a track keeps its groups open, a
 * solo-safe track counts as soloed, and a return is silenced by the solo of a return only.
 * Mirrors the engine's rule (studio-engine, `renderer.rs`).
 */
export function silencedTracks(tracks: readonly Track[], vcas: readonly Vca[] = []): Set<Id> {
  const byId = new Map(tracks.map((t) => [t.id, t]));
  const up = new Map(tracks.map((t) => [t.id, t.kind === "return" ? [] : ancestors(tracks, t.id)]));
  const kept = (t: Track) => t.solo || !!t.solo_safe;
  const open = new Set<Id>();
  for (const t of tracks) {
    if (!kept(t)) continue;
    open.add(t.id);
    for (const a of up.get(t.id)!) open.add(a);
  }
  const soloed = tracks.some((t) => t.solo);
  const soloedReturn = tracks.some((t) => t.solo && t.kind === "return");
  const mutedByVca = (t: Track) => vcas.some((v) => v.id === t.vca && v.mute);
  const out = new Set<Id>();
  for (const t of tracks) {
    const ups = up.get(t.id)!.map((a) => byId.get(a)!);
    const muted = mutedByVca(t) || ups.some((a) => a.mute || mutedByVca(a));
    const shut = t.kind === "return" ? soloedReturn && !kept(t) : soloed && !open.has(t.id) && !ups.some(kept);
    if (muted || shut) out.add(t.id);
  }
  return out;
}
