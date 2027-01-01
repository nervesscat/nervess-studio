import { useRef, type ReactNode } from "react";

/**
 * The dimmed studio behind a form. A click on it closes the form, unless something was typed or
 * changed there: then only its own buttons and Escape do, so a slip of the mouse loses nothing.
 */
export function FormOverlay({ onClose, className = "overlay", children }: { onClose: () => void; className?: string; children: ReactNode }) {
  const changed = useRef(false);
  return (
    <div
      className={className}
      onInput={() => (changed.current = true)}
      onPointerDown={(e) => {
        if (e.target === e.currentTarget && !changed.current) onClose();
      }}
    >
      {children}
    </div>
  );
}
