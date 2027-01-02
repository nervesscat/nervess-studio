import type { CSSProperties, MouseEvent, ReactNode } from "react";
import { startSweep, sweepMark, type Sweep } from "./sweep";
import "./widgets.css";

export interface ToggleProps {
  on: boolean;
  /** The new state; the click comes along for modifiers (Ctrl-click exclusive solo…). */
  onChange: (on: boolean, e: MouseEvent) => void;
  /** Text inside the button ("M", "S", "⏻"…). */
  label: ReactNode;
  /** Colour when on: a CSS colour or token, e.g. "var(--accent)" for mute. */
  color?: string;
  title?: string;
  disabled?: boolean;
  /** Wider pill instead of a square. */
  wide?: boolean;
  /** A track's mute, solo or arm: a drag from it over others sets them too. */
  sweep?: Sweep;
}

/** A small latching button: mute, solo, bypass, arm, on/off params. */
export function Toggle({ on, onChange, label, color, title, disabled, wide, sweep }: ToggleProps) {
  const style = color ? ({ "--w-on": color } as CSSProperties) : undefined;
  return (
    <button
      type="button"
      className={`w-toggle${on ? " is-on" : ""}${wide ? " is-wide" : ""}`}
      style={style}
      title={title}
      disabled={disabled}
      aria-pressed={on}
      data-sweep={sweep && sweepMark(sweep)}
      onPointerDown={sweep && ((e) => e.button === 0 && !(e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) && startSweep(e, sweep, !on))}
      onClick={(e) => {
        e.stopPropagation();
        onChange(!on, e);
      }}
    >
      {label}
    </button>
  );
}
