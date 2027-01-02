import { useRef, useState } from "react";

/**
 * The little field in which a knob's or a fader's value is typed: Enter or a click elsewhere
 * takes it, Escape leaves the value as it was. `onDone` gets null when there is nothing to take.
 */
export function TypedValue({ text, className, label, onDone }: { text: string; className: string; label?: string; onDone: (typed: string | null) => void }) {
  const [typed, setTyped] = useState(text);
  const done = useRef(false);
  /** The dial it was opened from with the keyboard: Enter and Escape go back to it. */
  const from = useRef<HTMLElement | SVGElement | null>(null);
  const finish = (take: boolean) => {
    if (done.current) return;
    done.current = true;
    onDone(take && typed !== text ? typed : null);
    from.current?.focus();
  };
  return (
    <input
      className={className}
      aria-label={label}
      autoFocus
      value={typed}
      onChange={(e) => setTyped(e.target.value)}
      onFocus={(e) => {
        from.current = e.relatedTarget?.getAttribute("role") === "slider" ? (e.relatedTarget as HTMLElement) : null;
        e.target.select();
      }}
      onBlur={() => {
        from.current = null;
        finish(true);
      }}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Escape") finish(false);
        if (e.key === "Enter") finish(true);
      }}
    />
  );
}
