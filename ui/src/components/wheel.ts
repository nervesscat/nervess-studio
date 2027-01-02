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

/** Turns closer together than this, with the pointer where it was, are one roll of the wheel. */
const ROLL_MS = 400;
const SAME_PLACE_PX = 8;

interface Roll {
  /** What lay under the pointer when it began. */
  on: EventTarget | null;
  at: number;
  x: number;
  y: number;
}

/** The roll a wheel event belongs to: the one under way, or a new one. */
export function rollOf(last: Roll | null, e: Pick<WheelEvent, "target" | "timeStamp" | "clientX" | "clientY">): Roll {
  const goesOn = last && e.timeStamp - last.at < ROLL_MS && Math.hypot(e.clientX - last.x, e.clientY - last.y) < SAME_PLACE_PX;
  return goesOn ? { ...last, at: e.timeStamp } : { on: e.target, at: e.timeStamp, x: e.clientX, y: e.clientY };
}

let roll: Roll | null = null;
if (typeof window !== "undefined") window.addEventListener("wheel", (e) => void (roll = rollOf(roll, e)), { capture: true, passive: true });

/**
 * The same for a control: only a roll that began on it turns it. One that scrolls a panel brings
 * control after control under the pointer, and each would take the scroll for its own and be changed.
 */
export const wheelTurnOn = (el: Element, e: WheelEvent): 1 | -1 | 0 => (roll?.on instanceof Node && el.contains(roll.on) ? wheelTurn(e) : 0);
