import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import "./widgets.css";

export interface PopoverProps {
  /** The button it hangs under; clicks on it are left to the button (it toggles). */
  anchor: RefObject<HTMLElement | null>;
  open: boolean;
  onClose: () => void;
  title?: string;
  children: ReactNode;
}

/**
 * A small settings panel under a button; closes on a click outside or Escape. That Escape is the
 * popover's alone: the selection its settings are for stays.
 */
export function Popover({ anchor, open, onClose, title, children }: PopoverProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: 0, top: 0 });
  const close = useRef(onClose);
  close.current = onClose;

  useLayoutEffect(() => {
    if (!open) return;
    const a = anchor.current?.getBoundingClientRect();
    const w = ref.current?.offsetWidth ?? 220;
    if (a) setPos({ left: Math.max(4, Math.min(a.left, window.innerWidth - w - 4)), top: a.bottom + 3 });
  }, [open, anchor]);

  useEffect(() => {
    if (!open) return;
    const down = (e: PointerEvent) => {
      const t = e.target as Node;
      if (ref.current?.contains(t) || anchor.current?.contains(t)) return;
      // A native <select> list or a context menu over the popover counts as inside.
      if ((t as Element).closest?.(".w-menu")) return;
      close.current();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      close.current();
      anchor.current?.focus();
    };
    window.addEventListener("pointerdown", down);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("pointerdown", down);
      window.removeEventListener("keydown", key, true);
    };
  }, [open, anchor]);

  if (!open) return null;
  return (
    <div ref={ref} className="w-pop" style={pos} role="dialog" aria-label={title}>
      {title && <div className="w-pop-title">{title}</div>}
      {children}
    </div>
  );
}
