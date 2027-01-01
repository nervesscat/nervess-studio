import { useEffect, useRef, type RefObject } from "react";

/**
 * Whether the pointer is down right now, for a panel that scrolls to what gets selected: a press on
 * the thing itself selects it too, and nothing may move under the pointer then.
 */
export function usePressed(): RefObject<boolean> {
  const pressed = useRef(false);
  useEffect(() => {
    const down = () => (pressed.current = true);
    const up = () => (pressed.current = false);
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
    return () => {
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", up, true);
    };
  }, []);
  return pressed;
}
