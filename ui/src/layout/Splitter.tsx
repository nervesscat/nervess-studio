import { useRef } from "react";

interface Props {
  /** "x" drags left/right (between columns), "y" up/down (between rows). */
  axis: "x" | "y";
  /** Called during the drag with the distance from where it started. */
  onDrag: (delta: number) => void;
  onStart?: () => void;
  onEnd?: () => void;
  /** Double-click (collapse the pane, for instance). */
  onDoubleClick?: () => void;
  title?: string;
}

/** A thin drag handle between two panes. */
export function Splitter({ axis, onDrag, onStart, onEnd, onDoubleClick, title }: Props) {
  const origin = useRef<number | null>(null);
  return (
    <div
      className={`splitter splitter-${axis}`}
      role="separator"
      aria-orientation={axis === "x" ? "vertical" : "horizontal"}
      title={title}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        origin.current = axis === "x" ? e.clientX : e.clientY;
        document.body.classList.add(`resizing-${axis}`);
        onStart?.();
      }}
      onPointerMove={(e) => {
        if (origin.current === null) return;
        onDrag((axis === "x" ? e.clientX : e.clientY) - origin.current);
      }}
      onPointerUp={(e) => {
        if (origin.current === null) return;
        origin.current = null;
        e.currentTarget.releasePointerCapture(e.pointerId);
        document.body.classList.remove(`resizing-${axis}`);
        onEnd?.();
      }}
      onDoubleClick={onDoubleClick}
    />
  );
}
