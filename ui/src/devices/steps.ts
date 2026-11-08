// Step patterns, for drawing: a row of per-step levels (0..1) with a step count. Found by the
// params' own ids (`step1`…`step16`, or `step_1`…) and their 0..1 range, so the trance gate
// draws its pattern and a sequencer whose steps mean something else (the filter sequencer's
// -4..4 offsets) draws none.

import type { ParamInfo } from "../api/types";

const STEP_ID = /^step_?(\d+)$/;

export interface StepLayout {
  /** The per-step level params, in step order. */
  steps: ParamInfo[];
  /** How many steps play (the pattern wraps after it), when the device has one. */
  length?: ParamInfo;
}

const stepNumber = (p: ParamInfo): number => Number(STEP_ID.exec(p.id)?.[1] ?? 0);

/** Two or more 0..1 step levels, with an optional "Steps" count. */
export function stepLayout(params: readonly ParamInfo[]): StepLayout | null {
  const steps = params
    .filter((p) => STEP_ID.test(p.id) && p.min === 0 && p.max === 1)
    .sort((a, b) => stepNumber(a) - stepNumber(b));
  if (steps.length < 2) return null;
  const length = params.find((p) => p.id === "length" && p.max === steps.length) ?? params.find((p) => p.id === "steps" && p.max === steps.length);
  return { steps, length };
}
