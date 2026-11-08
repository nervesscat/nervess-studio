// Pane size maths for the splitters. Pure.

export interface PaneLimits {
  min: number;
  max: number;
}

export const LIMITS = {
  browserWidth: { min: 160, max: 480 },
  logWidth: { min: 180, max: 560 },
  bottomHeight: { min: 120, max: 900 },
} satisfies Record<string, PaneLimits>;

/**
 * The new size of a pane dragged by `delta` px from `start`. `sign` is +1 when dragging towards
 * positive x/y grows the pane (a left sidebar's right edge), −1 when it shrinks it (a right
 * sidebar's left edge, a bottom pane's top edge). `room` caps it so the centre keeps space.
 */
export function dragSize(start: number, delta: number, sign: 1 | -1, lim: PaneLimits, room = Infinity): number {
  const max = Math.max(lim.min, Math.min(lim.max, room));
  return Math.round(Math.min(max, Math.max(lim.min, start + sign * delta)));
}
