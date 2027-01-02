import { useEffect, useRef, useState } from "react";
import { clamp, decimalPoint, snapStep, typedNumber } from "./scale";
import { wheelTurnOn } from "./wheel";
import "./widgets.css";

export interface NumberDragProps {
  value: number;
  min?: number;
  max?: number;
  step?: number;
  /** Readout; default the value itself, to three decimals. */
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

/** How long after a run of wheel or key steps the value is sent, and how long it shows unconfirmed. */
const SETTLE_MS = 250;
const HOLD_MS = 1500;

const HOW = "Drag, wheel or double-click to type";

/** A key that begins a number: on the focused field it starts typing one. */
const STARTS_NUMBER = /^[0-9.,-]$/;

/** A number you drag up/down, wheel, or type: double-click, or click it and write (Enter commits, Esc cancels). */
export function NumberDrag(props: NumberDragProps) {
  const { value, min = -Infinity, max = Infinity, step = 1, pixelsPerStep = 4, width, title, disabled } = props;
  // A drag or a notch lands on a whole step; what is typed is kept as it is.
  const fit = (v: number) => clamp(snapStep(v, step), min, max);
  const format = props.format ?? ((v: number) => String(Number(v.toFixed(3))));
  const [local, setLocal] = useState<number | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  /** What the field read when typing began: left like that, nothing is sent. */
  const before = useRef("");
  /** Typing begun from the keyboard gives the focus back to the field. */
  const byKey = useRef(false);
  const drag = useRef<{ y: number; acc: number; start: number; last: number } | null>(null);
  const el = useRef<HTMLDivElement>(null);
  const cb = useRef(props);
  cb.current = props;

  // Wheel and arrow keys: every step shows at once, and the run of them is one edit, sent when it
  // settles (as the knobs do): one undo takes it back. It goes to what the field showed when the
  // run began, also when the field is gone or shows something else by then.
  const pending = useRef<{ value: number; from: number; commit: (value: number) => void } | null>(null);
  const sent = useRef<number | null>(null);
  const settle = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const hold = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const send = () => {
    clearTimeout(settle.current);
    const p = pending.current;
    pending.current = null;
    if (!p || p.value === p.from) return setLocal(null);
    sent.current = p.value;
    p.commit(p.value);
  };
  useEffect(() => {
    if (drag.current) return;
    // The studio's answer to the run before this one: the steps since then still stand.
    const answer = sent.current !== null && Math.abs(sent.current - value) < 1e-6;
    if (pending.current && !answer) send();
    if (!pending.current) setLocal(null);
    sent.current = null;
  }, [value]);
  useEffect(
    () => () => {
      if (pending.current) send();
      clearTimeout(hold.current);
    },
    [],
  );
  const stepBy = (by: number) => {
    const from = pending.current?.value ?? local ?? cb.current.value;
    const v = fit(from + by);
    if (v === from) return;
    pending.current = { from: cb.current.value, commit: cb.current.onCommit, ...pending.current, value: v };
    setLocal(v);
    cb.current.onChange?.(v);
    clearTimeout(settle.current);
    settle.current = setTimeout(send, SETTLE_MS);
    expire();
  };
  /** A value the studio refuses leaves the field as it was: show that again. */
  const expire = () => {
    clearTimeout(hold.current);
    hold.current = setTimeout(() => !drag.current && !pending.current && setLocal(null), HOLD_MS);
  };

  // Wheel: one step per notch.
  useEffect(() => {
    const node = el.current;
    if (!node) return;
    const onWheel = (e: WheelEvent) => {
      const turn = wheelTurnOn(node, e);
      if (cb.current.disabled || e.ctrlKey || !turn) return;
      e.preventDefault();
      stepBy(turn * (cb.current.step ?? 1) * (e.shiftKey ? 10 : 1));
    };
    node.addEventListener("wheel", onWheel, { passive: false });
    return () => node.removeEventListener("wheel", onWheel);
  });

  const shown = local ?? value;

  /** Starts typing, from the whole value or from the first key of a new one. */
  const type = (key?: string) => {
    if (disabled) return;
    if (pending.current) send();
    before.current = format(shown);
    setEditing(key ?? before.current);
  };
  useEffect(() => {
    if (editing !== null || !byKey.current) return;
    byKey.current = false;
    el.current?.focus();
  }, [editing]);

  if (editing !== null) {
    const done = (ok: boolean) => {
      if (ok && editing !== before.current) {
        const v = (props.parse ?? parseFloat)(decimalPoint(editing));
        const f = typedNumber(v, step, min, max);
        if (Number.isFinite(v) && f !== shown) {
          setLocal(f);
          props.onCommit(f);
          expire();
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
        onFocus={(e) => (editing === before.current ? e.target.select() : e.target.setSelectionRange(editing.length, editing.length))}
        onBlur={() => {
          byKey.current = false;
          done(true);
        }}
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
      onPointerCancel={() => {
        if (!drag.current) return;
        drag.current = null;
        setLocal(null);
        props.onChange?.(value);
      }}
      onDoubleClick={() => type()}
      onKeyDown={(e) => {
        const first = STARTS_NUMBER.test(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey;
        if (e.key === "Enter" || first) {
          // The key is written here, so the new field must not get it a second time.
          e.preventDefault();
          e.stopPropagation();
          byKey.current = true;
          type(first ? e.key : undefined);
        }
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
