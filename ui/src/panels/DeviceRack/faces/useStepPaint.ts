import { useEffect, useRef, useState } from "react";

/** Steps of one row being drawn or wiped in one drag. */
export interface StepStroke {
  row: number;
  on: boolean;
  accent: boolean;
  steps: readonly number[];
}

/** The stroke with the pointer now on `step`: every step since the last one joins it. */
export function extendStroke(s: StepStroke, step: number): StepStroke {
  const last = s.steps[s.steps.length - 1];
  const dir = Math.sign(step - last);
  const steps = [...s.steps];
  for (let i = last + dir; dir !== 0 && i !== step + dir; i += dir) if (!steps.includes(i)) steps.push(i);
  return steps.length === s.steps.length ? s : { ...s, steps };
}

/**
 * Drawing steps with a drag along a row: the first step says whether it draws or wipes, and the
 * whole stroke is handed over once, when the button is let go. `stroke` is there to be shown.
 */
export function useStepPaint(onDone: (stroke: StepStroke) => void | Promise<unknown>) {
  const [stroke, setStroke] = useState<StepStroke | null>(null);
  const live = useRef<StepStroke | null>(null);
  const done = useRef(onDone);
  done.current = onDone;
  const put = (s: StepStroke | null) => {
    live.current = s;
    setStroke(s);
  };
  useEffect(() => {
    const up = () => {
      const s = live.current;
      if (!s) return;
      live.current = null;
      // Shown until the studio has it, so the steps do not blink.
      void Promise.resolve(done.current(s)).finally(() => !live.current && setStroke(null));
    };
    const cancel = () => live.current && put(null);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    return () => {
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
    };
  }, []);
  return {
    stroke,
    start: (row: number, step: number, on: boolean, accent: boolean) => put({ row, on, accent, steps: [step] }),
    over: (row: number, step: number) => live.current?.row === row && put(extendStroke(live.current, step)),
  };
}
