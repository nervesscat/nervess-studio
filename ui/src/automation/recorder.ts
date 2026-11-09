import type { AutomationMode, AutomationPoint, AutomationTarget, Beats, Command } from "../api/types";
import { records } from "./modes";

/** Tolerance for thinning a recorded pass (a fraction of the target's range). */
export const PASS_THIN = 0.004;

/**
 * One recorded pass of a control (a fader, a knob) over a lane, as a console records it:
 * - touch: from the first move until the control is let go;
 * - latch: from the first move until the transport stops, holding the last value;
 * - write: from where playback started until it stops, holding the first value before the move.
 * The pass becomes one `write_automation` command, thinned by the studio.
 */
export class Pass {
  readonly points: AutomationPoint[] = [];
  constructor(
    readonly target: AutomationTarget,
    readonly mode: AutomationMode,
    /** Where playback started (write passes start there). */
    readonly playedFrom: Beats,
  ) {}

  /** The control moved to `value` at `beat` (beats only go forward; a loop jump ends nothing). */
  move(beat: Beats, value: number) {
    const last = this.points[this.points.length - 1];
    if (last && beat < last.beat) return;
    if (last && beat === last.beat) last.value = value;
    else this.points.push({ beat, value });
  }

  /** Whether letting go of the control ends this pass (touch). */
  get endsOnRelease(): boolean {
    return this.mode === "touch";
  }

  /** The pass, ended at `beat` (the release for touch, the stop otherwise); null if it never moved. */
  finish(beat: Beats): Command | null {
    if (!this.points.length) return null;
    const pts = [...this.points];
    const first = pts[0];
    const from = this.mode === "write" ? Math.min(this.playedFrom, first.beat) : first.beat;
    if (from < first.beat) pts.unshift({ beat: from, value: first.value });
    const last = pts[pts.length - 1];
    const to = Math.max(beat, last.beat);
    if (this.mode !== "touch" && to > last.beat) pts.push({ beat: to, value: last.value });
    return { type: "write_automation", target: this.target, from, to: Math.max(to, from), points: pts, thin: PASS_THIN };
  }
}

/** Opens a pass for a control's move, if its channel records in `mode` and the transport plays. */
export function startPass(mode: AutomationMode, playing: boolean, target: AutomationTarget, playedFrom: Beats): Pass | null {
  return playing && records(mode) ? new Pass(target, mode, playedFrom) : null;
}
