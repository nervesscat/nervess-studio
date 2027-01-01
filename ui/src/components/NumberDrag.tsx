import { useEffect, useRef, useState } from "react";
import { clamp, snapStep } from "./scale";
import "./widgets.css";

export interface NumberDragProps {
  value: number;
  min?: number;
  max?: number;
  step?: number;
  /** Readout; default trims the value to the step's decimals. */
  format?: (value: number) => string;
  /** Parses typed text; default `parseFloat`. */
  parse?: (text: string) => number;
  /** Pixels of drag per step (default 4; Shift multiplies by ten). */
  pixelsPerStep?: number;
  /** Its usual width in px; a longer value widens the field rather than running out of it. */
  width?: number;
  title?: string;
  disabled?: boolean;
  onChange?: (value: number) => void;
  onCommit: (value: number) => void;
}

const HOW = "Drag, wheel or double-click to type";

/** A number you drag up/down, wheel, or double-click to type (Enter commits, Esc cancels). */
export function NumberDrag(props: NumberDragProps) {
  const { value, min = -Infinity, max = Infinity, step = 1, pixelsPerStep = 4, width, title, disabled } = props;
  const fit = (v: number) => clamp(snapStep(v, step, Number.isFinite(min) ? min : 0), min, max);
  const format = props.format ?? ((v: number) => String(snapStep(v, step)));
  const [local, setLocal] = useState<number | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const drag = useRef<{ y: number; acc: number; start: number; last: number } | null>(null);
  const el = useRef<HTMLDivElement>(null);
  const cb = useRef(props);
  cb.current = props;

  // What the last key or wheel step sent: the next one starts there, not at the value before it.
  const sent = useRef<{ value: number; at: number } | null>(null);
  useEffect(() => {
    if (!drag.current) setLocal(null);
    if (sent.current && Math.abs(sent.current.value - value) < 1e-9) sent.current = null;
  }, [value]);
  const hold = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(hold.current), []);
  const stepBy = (by: number) => {
    const s = sent.current;
    const from = s && performance.now() - s.at < 600 ? s.value : cb.current.value;
    const v = fit(from + by);
    if (v === from) return;
    sent.current = { value: v, at: performance.now() };
    setLocal(v);
    // A step the studio refuses leaves the value as it was: show that again.
    clearTimeout(hold.current);
    hold.current = setTimeout(() => !drag.current && setLocal(null), 1500);
    cb.current.onCommit(v);
  };

  // Wheel: one step per notch, committed straight away (it is discrete already).
  useEffect(() => {
    const node = el.current;
    if (!node) return;
    const onWheel = (e: WheelEvent) => {
      if (cb.current.disabled || e.ctrlKey) return;
      e.preventDefault();
      const s = cb.current.step ?? 1;
      stepBy((e.deltaY < 0 ? s : -s) * (e.shiftKey ? 10 : 1));
    };
    node.addEventListener("wheel", onWheel, { passive: false });
    return () => node.removeEventListener("wheel", onWheel);
  });

  const shown = local ?? value;

  if (editing !== null) {
    const done = (ok: boolean) => {
      if (ok) {
        const v = (props.parse ?? parseFloat)(editing);
        if (Number.isFinite(v)) {
          const f = fit(v);
          setLocal(f);
          props.onCommit(f);
        }
      }
      setEditing(null);
    };
    return (
      <input
        className="w-number is-editing"
        style={width ? { width } : undefined}
        autoFocus
        value={editing}
        onChange={(e) => setEditing(e.target.value)}
        onFocus={(e) => e.target.select()}
        onBlur={() => done(true)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter") done(true);
          if (e.key === "Escape") done(false);
        }}
      />
    );
  }

  return (
    <div
      ref={el}
      className={`w-number${local !== null ? " is-active" : ""}${disabled ? " is-disabled" : ""}`}
      style={width ? { minWidth: width } : undefined}
      title={title ? `${title} (drag, wheel or double-click to type)` : HOW}
      // Inside a label with its own tooltip, the field says what it is too, not only how it is set.
      onPointerEnter={(e) => {
        const about = title ? null : e.currentTarget.parentElement?.closest<HTMLElement>("[title]")?.title;
        if (about) e.currentTarget.title = `${about}\n${HOW}`;
      }}
      tabIndex={disabled ? -1 : 0}
      onPointerDown={(e) => {
        if (disabled || e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { y: e.clientY, acc: 0, start: value, last: value };
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d) return;
        d.acc += (d.y - e.clientY) / (pixelsPerStep * (e.shiftKey ? 10 : 1));
        d.y = e.clientY;
        const v = fit(d.start + Math.trunc(d.acc) * step);
        if (v !== d.last) {
          d.last = v;
          setLocal(v);
          props.onChange?.(v);
        }
      }}
      onPointerUp={() => {
        const d = drag.current;
        drag.current = null;
        if (d && d.last !== d.start) props.onCommit(d.last);
        else setLocal(null);
      }}
      onDoubleClick={() => !disabled && setEditing(format(value))}
      onKeyDown={(e) => {
        if (e.key === "Enter") setEditing(format(value));
        const dir = e.key === "ArrowUp" ? 1 : e.key === "ArrowDown" ? -1 : 0;
        if (dir) {
          e.preventDefault();
          e.stopPropagation();
          stepBy(dir * step * (e.shiftKey ? 10 : 1));
        }
      }}
    >
      {format(shown)}
    </div>
  );
}
