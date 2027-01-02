/**
 * Which way a wheel turns the control under it: up (1), down (-1), or not at all (0) when two
 * fingers went sideways, which scrolls the panel. With Shift held a browser turns an ordinary
 * wheel sideways itself: that is still up and down.
 */
export function wheelTurn(e: Pick<WheelEvent, "deltaX" | "deltaY" | "shiftKey">): 1 | -1 | 0 {
  if (!e.shiftKey && Math.abs(e.deltaX) > Math.abs(e.deltaY)) return 0;
  const d = e.deltaY || (e.shiftKey ? e.deltaX : 0);
  return d < 0 ? 1 : d > 0 ? -1 : 0;
}
