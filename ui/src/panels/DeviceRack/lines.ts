// A device whose groups of controls do not fit the rack side by side: they go on more lines when the
// rack is tall enough, so the filter is not past the edge above empty space.

import { useLayoutEffect, useState, type RefObject } from "react";

/** On how many lines boxes of these widths fall in a row `room` wide that wraps. */
function linesIn(widths: readonly number[], gap: number, room: number): number {
  let lines = 1;
  let x = 0;
  for (const w of widths) {
    if (x > 0 && x + gap + w > room) {
      lines += 1;
      x = w;
    } else x += (x > 0 ? gap : 0) + w;
  }
  return lines;
}

/**
 * The width to wrap at: none while one line fits `room` or only one line fits the height; else the
 * narrowest that keeps to the fewest lines that fit `room`, or to `maxLines` when none does.
 */
export function wrapWidth(widths: readonly number[], gap: number, room: number, maxLines: number): number | null {
  const total = widths.reduce((a, w) => a + w, 0) + gap * Math.max(0, widths.length - 1);
  if (total <= room || maxLines < 2) return null;
  const candidates = new Set<number>();
  widths.forEach((_, i) => {
    let sum = 0;
    for (let j = i; j < widths.length; j++) candidates.add((sum += widths[j] + (j > i ? gap : 0)));
  });
  const widest = Math.max(...widths);
  const sorted = [...candidates].filter((w) => w >= widest).sort((a, b) => a - b);
  let best = total;
  for (let lines = 2; lines <= maxLines; lines++) {
    best = sorted.find((w) => linesIn(widths, gap, w) <= lines) ?? best;
    if (best <= room) break;
  }
  return best < total ? best : null;
}

/**
 * The width for the element at `ref` (a row of groups in a device card), measured again when the
 * rack or a group changes size, and when `groups` (what is shown) changes.
 */
export function useLines(ref: RefObject<HTMLElement | null>, groups: string): number | undefined {
  const [width, setWidth] = useState<number>();
  useLayoutEffect(() => {
    const el = ref.current;
    const body = el?.parentElement;
    const card = el?.closest<HTMLElement>(".rack-card");
    const chain = card?.parentElement;
    if (!el || !body || !card || !chain || typeof ResizeObserver === "undefined") return;
    const px = (v: string) => parseFloat(v) || 0;
    const measure = () => {
      const boxes = [...el.children] as HTMLElement[];
      if (!boxes.length || !chain.clientWidth) return;
      const own = getComputedStyle(el);
      const around = getComputedStyle(body);
      const gap = px(own.columnGap);
      const padX = px(own.paddingLeft) + px(own.paddingRight);
      const beside = [...body.children].filter((c) => c !== el).reduce((a, c) => a + (c as HTMLElement).offsetWidth + px(around.columnGap), 0);
      const chainPad = getComputedStyle(chain);
      const room = chain.clientWidth - px(chainPad.paddingLeft) - px(chainPad.paddingRight) - 2 - px(around.paddingLeft) - px(around.paddingRight) - beside - padX;
      const height = card.getBoundingClientRect().bottom - body.getBoundingClientRect().top - px(around.paddingTop) - px(around.paddingBottom) - px(own.paddingTop) - px(own.paddingBottom);
      const line = Math.max(...boxes.map((b) => b.offsetHeight));
      const rowGap = px(own.rowGap);
      const w = wrapWidth(boxes.map((b) => b.getBoundingClientRect().width), gap, room, Math.floor((height + rowGap) / (line + rowGap)));
      // Rounded up: half a pixel short would push the last group to one more line.
      setWidth(w === null ? undefined : Math.ceil(w + padX) + 1);
    };
    const size = new ResizeObserver(measure);
    size.observe(chain);
    size.observe(card);
    for (const b of el.children) size.observe(b);
    measure();
    return () => size.disconnect();
  }, [ref, groups]);
  return width;
}
