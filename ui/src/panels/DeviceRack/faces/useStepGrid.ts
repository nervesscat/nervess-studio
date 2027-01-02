import { useRef, useState, type KeyboardEvent } from "react";

/**
 * A step grid on the keyboard, the same for every drum machine: one step is in the Tab order, the
 * arrows walk the grid (past a page's edge to the next page), Space or Enter sets or clears the
 * step, A makes an accent, Delete clears it. None of these reaches the rack, where Delete takes the
 * whole device away. A step is found by its `data-cell`.
 */
export function useStepGrid({ rows, steps, size, page, pages, setPage }: { rows: number; steps: number; size: number; page: number; pages: number; setPage: (page: number) => void }) {
  const grid = useRef<HTMLDivElement>(null);
  /** The row, and the step on its page, that Tab comes to. */
  const [focus, setFocus] = useState<[number, number]>([0, 0]);

  const move = (r: number, s: number) => {
    const row = Math.max(0, Math.min(rows - 1, r));
    let step = s;
    let pg = page;
    if (step < 0) [step, pg] = page > 0 ? [size - 1, page - 1] : [0, page];
    else if (step >= size) [step, pg] = page < pages - 1 ? [0, page + 1] : [size - 1, page];
    step = Math.min(step, steps - pg * size - 1); // a clip may end inside its last bar
    setFocus([row, step]);
    const target = () => grid.current?.querySelector<HTMLElement>(`[data-cell="${row}:${step}"]`)?.focus();
    // Same page: the button is there now; another page renders first.
    if (pg === page) target();
    else {
      setPage(pg);
      requestAnimationFrame(target);
    }
  };

  const onKey = (e: KeyboardEvent, r: number, i: number, on: boolean, hit: (accent: boolean) => void) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const d = { ArrowLeft: [0, -1], ArrowRight: [0, 1], ArrowUp: [-1, 0], ArrowDown: [1, 0] }[e.key];
    if (d) move(r + d[0], i + d[1]);
    else if (e.key === " " || e.key === "Enter") !e.repeat && hit(e.shiftKey);
    else if (e.key === "a" || e.key === "A") hit(true);
    else if (e.key === "Delete" || e.key === "Backspace") on && hit(false);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  return { grid, focus, setFocus, onKey };
}
