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

/** Keyboard steps in px: an arrow, and Shift+arrow. */
export const KEY_STEP = 10;
export const KEY_STEP_BIG = 40;

/**
 * The distance a key moves the splitter along `axis`, or null for a key it ignores: the
 * arrows of its axis (ArrowLeft / ArrowRight across columns, Up / Down between rows).
 */
export function keyDelta(axis: "x" | "y", key: string, shift: boolean): number | null {
  const step = shift ? KEY_STEP_BIG : KEY_STEP;
  const dir = axis === "x" ? { ArrowLeft: -1, ArrowRight: 1 }[key] : { ArrowUp: -1, ArrowDown: 1 }[key];
  return dir === undefined ? null : dir * step;
}

/**
 * A thin drag handle between two panes. It also takes keyboard focus (Tab): the arrows of its
 * axis resize (Shift for bigger steps), Enter does what a double-click does.
 */
export function Splitter({ axis, onDrag, onStart, onEnd, onDoubleClick, title }: Props) {
  const origin = useRef<number | null>(null);
  return (
    <div
      className={`splitter splitter-${axis}`}
      role="separator"
      aria-orientation={axis === "x" ? "vertical" : "horizontal"}
      title={title}
      tabIndex={0}
      onKeyDown={(e) => {
        if (e.key === "Enter" && onDoubleClick) {
          e.preventDefault();
          onDoubleClick();
          return;
        }
        const d = keyDelta(axis, e.key, e.shiftKey);
        if (d === null) return;
        // A keyboard step is a drag of `d` from where the pane is now.
        e.preventDefault();
        e.stopPropagation();
        onStart?.();
        onDrag(d);
        onEnd?.();
      }}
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
      onPointerCancel={() => {
        if (origin.current === null) return;
        // Back to where it was.
        onDrag(0);
        origin.current = null;
        document.body.classList.remove(`resizing-${axis}`);
        onEnd?.();
      }}
      onDoubleClick={onDoubleClick}
    />
  );
}
