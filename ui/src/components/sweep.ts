// Holding the pointer down on a mute, solo or record button and dragging over others sets them all
// to what the first became, in the playlist and the mixer alike. One undo step.

import type { Command, Id } from "../api/types";
import { useStudio } from "../store";

export type SweepKind = "mute" | "solo" | "armed";
export interface Sweep {
  kind: SweepKind;
  track: Id;
}

/** A button's mark in the page, so a drag can tell what it passes over. */
export const sweepMark = (s: Sweep) => `${s.kind}:${s.track}`;

export const sweepCommand = (kind: SweepKind, track: Id, on: boolean): Command => ({ type: `set_track_${kind}`, track, [kind]: on });

/** Points from one place to the next, close enough that a quick drag misses no button. */
export function between(x0: number, y0: number, x1: number, y1: number, step = 8): [number, number][] {
  const n = Math.max(1, Math.ceil(Math.hypot(x1 - x0, y1 - y0) / step));
  return Array.from({ length: n }, (_, i) => [x0 + ((x1 - x0) * (i + 1)) / n, y0 + ((y1 - y0) * (i + 1)) / n]);
}

/** Starts at the button pressed; `on` is what it becomes. A press that leads nowhere stays a click. */
export function startSweep(e: { clientX: number; clientY: number }, first: Sweep, on: boolean) {
  const passed = new Set<Id>([first.track]);
  const run = useStudio.getState().oneStep();
  let [x, y] = [e.clientX, e.clientY];
  let last: Promise<unknown> = Promise.resolve();
  const apply = (track: Id) => {
    last = run(sweepCommand(first.kind, track, on));
  };
  const move = (m: PointerEvent) => {
    for (const [px, py] of between(x, y, m.clientX, m.clientY)) {
      const mark = document.elementFromPoint(px, py)?.closest<HTMLElement>("[data-sweep]")?.dataset.sweep;
      const [kind, id] = mark?.split(":") ?? [];
      if (kind !== first.kind || passed.has(Number(id))) continue;
      if (passed.size === 1) apply(first.track);
      passed.add(Number(id));
      apply(Number(id));
    }
    [x, y] = [m.clientX, m.clientY];
  };
  const stop = () => {
    window.removeEventListener("pointermove", move, true);
    window.removeEventListener("pointerup", up, true);
    window.removeEventListener("pointercancel", cancel, true);
  };
  const up = () => {
    stop();
    if (passed.size === 1) return;
    // Let go over the first button again: that is the end of the drag, not a click on it.
    const swallow = (c: Event) => c.stopPropagation();
    window.addEventListener("click", swallow, true);
    setTimeout(() => window.removeEventListener("click", swallow, true));
  };
  const cancel = () => {
    stop();
    if (passed.size > 1) void last.then(() => useStudio.getState().undo());
  };
  window.addEventListener("pointermove", move, true);
  window.addEventListener("pointerup", up, true);
  window.addEventListener("pointercancel", cancel, true);
}
