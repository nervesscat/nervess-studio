import { useEffect, useState } from "react";

/**
 * The info line: the `data-hint` of what the pointer is over (the nearest element that has
 * one), for the status bar, as a DAW's info view explains the control under the mouse. Panels
 * put what a gesture does there instead of in their title bars.
 */
export function hintAt(el: Element | null): string | null {
  const h = el?.closest?.("[data-hint]")?.getAttribute("data-hint");
  return h ? h : null;
}

export function useHoverHint(): string | null {
  const [hint, setHint] = useState<string | null>(null);
  useEffect(() => {
    const over = (e: PointerEvent) => setHint(hintAt(e.target as Element | null));
    const out = (e: PointerEvent) => !e.relatedTarget && setHint(null);
    document.addEventListener("pointerover", over, true);
    // After the panels: one canvas says something else from row to row.
    document.addEventListener("pointermove", over);
    document.addEventListener("pointerout", out, true);
    return () => {
      document.removeEventListener("pointerover", over, true);
      document.removeEventListener("pointermove", over);
      document.removeEventListener("pointerout", out, true);
    };
  }, []);
  return hint;
}
