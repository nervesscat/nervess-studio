// Ripple editing: with ripple on, deleting clips closes the gap they leave on their track (what
// follows moves earlier), and lengthening or shortening a clip pushes or pulls what follows it.
// Only the edited tracks move; markers and other tracks stay. Pure: it builds the commands, run
// as one batch (one undo step).

import type { Clip, Command, Id } from "../../api/types";
import { roundBeats } from "../../lib/time";

const EPS = 1e-9;

type Span = [number, number];

/** Spans merged into disjoint, sorted ones. */
function merge(spans: Span[]): Span[] {
  const sorted = [...spans].sort((a, b) => a[0] - b[0]);
  const out: Span[] = [];
  for (const s of sorted) {
    const last = out[out.length - 1];
    if (last && s[0] <= last[1] + EPS) last[1] = Math.max(last[1], s[1]);
    else out.push([s[0], s[1]]);
  }
  return out;
}

/** `spans` minus `holes`. */
function subtract(spans: Span[], holes: Span[]): Span[] {
  let out = spans;
  for (const [h0, h1] of holes) {
    out = out.flatMap(([a, b]): Span[] => {
      if (h1 <= a + EPS || h0 >= b - EPS) return [[a, b]];
      const parts: Span[] = [];
      if (h0 > a + EPS) parts.push([a, h0]);
      if (h1 < b - EPS) parts.push([h1, b]);
      return parts;
    });
  }
  return out;
}

/**
 * Removes `ids` and, per track, closes the gaps they leave: time no other clip of the track still
 * covers. Each later clip moves earlier by the gap before it.
 */
export function rippleDelete(clips: readonly Clip[], ids: readonly Id[]): Command[] {
  const gone = new Set(ids);
  const cmds: Command[] = ids.map((clip) => ({ type: "remove_clip", clip }));
  const tracks = new Set(clips.filter((c) => gone.has(c.id)).map((c) => c.track));
  for (const t of tracks) {
    const removed = clips.filter((c) => c.track === t && gone.has(c.id));
    const kept = clips.filter((c) => c.track === t && !gone.has(c.id));
    const gaps = subtract(
      merge(removed.map((c) => [c.start, c.start + c.length])),
      merge(kept.map((c) => [c.start, c.start + c.length])),
    );
    for (const c of kept) {
      const shift = gaps.filter(([, b]) => b <= c.start + EPS).reduce((sum, [a, b]) => sum + b - a, 0);
      if (shift > EPS) cmds.push({ type: "move_clip", clip: c.id, start: roundBeats(Math.max(0, c.start - shift)), track: null });
    }
  }
  return cmds;
}

/**
 * The resize commands for clips getting new lengths, and the moves of what starts at or after a
 * resized clip's old end on its track, by how much that end moved (the latest end wins).
 */
export function rippleResize(clips: readonly Clip[], lengths: ReadonlyMap<Id, number>): Command[] {
  const cmds: Command[] = [];
  const shifts = new Map<Id, number>();
  for (const [id, length] of lengths) {
    const c = clips.find((x) => x.id === id);
    if (!c || Math.abs(length - c.length) < EPS) continue;
    cmds.push({ type: "resize_clip", clip: id, length });
    const end = c.start + c.length;
    const d = length - c.length;
    for (const o of clips) {
      if (o.track !== c.track || lengths.has(o.id) || o.start < end - EPS) continue;
      // Clips after several resized ones move by the sum of what each in front of them moved.
      shifts.set(o.id, (shifts.get(o.id) ?? 0) + d);
    }
  }
  for (const [id, d] of shifts) {
    const c = clips.find((x) => x.id === id)!;
    if (Math.abs(d) > EPS) cmds.push({ type: "move_clip", clip: id, start: roundBeats(Math.max(0, c.start + d)), track: null });
  }
  return cmds;
}
