import type { AutomationMode, AutomationTarget } from "../api/types";
import { playheadAt } from "../lib/time";
import { currentBeat, transportNow, useStudio } from "../store";
import { targetKey } from "./model";
import { startPass, type Pass } from "./recorder";

/** Passes being recorded, by target: a latch or write pass outlives the gesture until stop. */
const open = new Map<string, Pass>();
let watching = false;

const now = () => (typeof performance !== "undefined" ? performance.now() : Date.now());

/** When the transport stops, every open pass ends where it stopped and is written. */
function watchStop() {
  if (watching) return;
  watching = true;
  useStudio.subscribe((s, prev) => {
    if (!prev.transport.playing || s.transport.playing || !open.size) return;
    // The stopped transport holds the exact position where it stopped (the store's, not an extrapolation).
    const stoppedAt = playheadAt(s.transport, now(), prev.project?.tempo_bpm ?? 120, prev.project?.loop_region);
    const cmds = [...open.values()].flatMap((p) => p.finish(stoppedAt) ?? []);
    open.clear();
    if (cmds.length) void s.run(...cmds);
  });
}

/**
 * A control on a channel in `mode` moved to `value`: true when the move went into a recorded
 * pass (the caller then does not set the control's own value), false when it should play as a
 * plain edit.
 */
export function recordMove(mode: AutomationMode, target: AutomationTarget, value: number): boolean {
  const key = targetKey(target);
  let pass = open.get(key);
  if (!pass) {
    const transport = useStudio.getState().transport;
    pass = startPass(mode, transport.playing, target, transportNow().position_beats) ?? undefined;
    if (!pass) return false;
    open.set(key, pass);
    watchStop();
  }
  pass.move(currentBeat(), value);
  return true;
}

/** The control was let go: a touch pass ends here and is written. True if a pass is open. */
export function releaseMove(target: AutomationTarget, value: number): boolean {
  const key = targetKey(target);
  const pass = open.get(key);
  if (!pass) return false;
  pass.move(currentBeat(), value);
  if (pass.endsOnRelease) {
    open.delete(key);
    const cmd = pass.finish(currentBeat());
    if (cmd) void useStudio.getState().run(cmd);
  }
  return true;
}
