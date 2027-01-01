import { useState } from "react";
import type { Unit } from "../api/types";
import { formatValue, fromNorm, isStepped, parseValue, toNorm, type ScaleParam } from "./scale";
import { useDragValue } from "./useDragValue";
import "./widgets.css";

export interface KnobProps {
  value: number;
  min: number;
  max: number;
  default: number;
  unit: Unit;
  choices?: readonly string[];
  label?: string;
  /** The accessible name when it differs from the visible label (or there is none). */
  ariaLabel?: string;
  /** Diameter in px (default 34). */
  size?: number;
  /** Arc from the centre value instead of from the minimum (default: when min < 0 < max). */
  bipolar?: boolean;
  /** The value a bipolar arc starts from (default 0): 100% for a width that runs 0 to 200%. */
  centre?: number;
  /** Overrides the unit's readout… */
  format?: (value: number) => string;
  /** …and how typed text reads back. */
  parse?: (text: string) => number | null;
  disabled?: boolean;
  /** Driven by an automation lane: drawn with a ring in the automation colour. */
  automated?: boolean;
  title?: string;
  onChange?: (value: number) => void;
  onCommit: (value: number) => void;
  /** Where the human usually leaves this control (a tick on the ring; U jumps there). */
  usual?: number;
}

const START = -135;
const SWEEP = 270;

/** Point on a circle, angle in degrees clockwise from 12 o'clock. */
function polar(c: number, r: number, deg: number): [number, number] {
  const a = ((deg - 90) * Math.PI) / 180;
  return [c + r * Math.cos(a), c + r * Math.sin(a)];
}

function arc(c: number, r: number, from: number, to: number): string {
  if (Math.abs(to - from) < 0.01) return "";
  const [a, b] = from < to ? [from, to] : [to, from];
  const [x0, y0] = polar(c, r, a);
  const [x1, y1] = polar(c, r, b);
  return `M${x0} ${y0}A${r} ${r} 0 ${b - a > 180 ? 1 : 0} 1 ${x1} ${y1}`;
}

/**
 * A rotary control: drag vertically (Shift fine), wheel, arrows, double-click to default;
 * Ctrl-click (or Enter while focused) to type a value.
 */
export function Knob(props: KnobProps) {
  const { min, max, unit, choices, label, size = 34, disabled } = props;
  const p: ScaleParam = { min, max, default: props.default, unit, choices };
  const stepped = isStepped(p);
  const { shown, active, bind } = useDragValue({
    value: props.value,
    toNorm: (v) => toNorm(v, p),
    fromNorm: (n) => fromNorm(n, p),
    defaultValue: props.default,
    onChange: props.onChange,
    onCommit: props.onCommit,
    range: stepped ? Math.max(60, (max - min) * 12) : 200,
    step: stepped ? 1 / Math.max(1, max - min) : 0.01,
    disabled,
  });
  const [hover, setHover] = useState(false);
  const [typing, setTyping] = useState<string | null>(null);

  const bipolar = props.bipolar ?? (min < 0 && max > 0);
  const n = toNorm(shown, p);
  const zero = bipolar ? toNorm(props.centre ?? 0, p) : 0;
  const c = size / 2;
  const r = c - 3;
  const angle = START + n * SWEEP;
  const [hx, hy] = polar(c, r - 4, angle);
  const text = props.format ? props.format(shown) : formatValue(shown, unit, choices);
  const usual = props.usual !== undefined && Number.isFinite(props.usual) ? Math.min(max, Math.max(min, props.usual)) : undefined;
  const usualText = usual !== undefined ? (props.format ? props.format(usual) : formatValue(usual, unit, choices)) : "";
  const [ux, uy] = usual !== undefined ? polar(c, r, START + toNorm(usual, p) * SWEEP) : [0, 0];

  return (
    <div
      className={`w-knob${active ? " is-active" : ""}${disabled ? " is-disabled" : ""}${props.automated ? " is-automated" : ""}`}
      data-hint={`${label ? `${label}: ` : ""}drag or wheel to change (Shift: fine) · double-click: default · Ctrl-click or Enter: type a value${usual !== undefined ? " · U: where you usually leave it" : ""}`}
      title={(props.title ?? (label ? `${label}: ${text}` : text)) + (usual !== undefined ? ` (you usually: ${usualText}; U to go there)` : "")}
      onPointerEnter={() => setHover(true)}
      onPointerLeave={() => setHover(false)}
    >
      <svg
        width={size}
        height={size}
        tabIndex={disabled ? -1 : 0}
        role="slider"
        aria-label={props.ariaLabel ?? label}
        aria-valuemin={min}
        aria-valuemax={max}
        aria-valuenow={shown}
        aria-valuetext={text}
        {...bind}
        onPointerDown={(e) => {
          if ((e.ctrlKey || e.metaKey) && !disabled) {
            e.preventDefault();
            setTyping(text);
            return;
          }
          bind.onPointerDown(e);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !disabled) {
            e.preventDefault();
            setTyping(text);
            return;
          }
          if ((e.key === "u" || e.key === "U") && usual !== undefined && !disabled && !e.ctrlKey && !e.metaKey && !e.altKey) {
            e.preventDefault();
            e.stopPropagation();
            props.onCommit(usual);
            return;
          }
          bind.onKeyDown(e);
        }}
      >
        <circle className="w-knob-face" cx={c} cy={c} r={r - 2} />
        <path className="w-knob-track" d={arc(c, r, START, START + SWEEP)} />
        <path className="w-knob-value" d={arc(c, r, START + zero * SWEEP, angle)} />
        <line className="w-knob-hand" x1={c} y1={c} x2={hx} y2={hy} />
        {usual !== undefined && <circle className="w-knob-usual" cx={ux} cy={uy} r={1.8} />}
      </svg>
      {typing !== null ? (
        <input
          className="w-knob-input"
          autoFocus
          value={typing}
          onChange={(e) => setTyping(e.target.value)}
          onFocus={(e) => e.target.select()}
          onBlur={() => setTyping(null)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Escape") setTyping(null);
            if (e.key === "Enter") {
              const v = props.parse ? props.parse(typing) : parseValue(typing, p);
              if (v !== null && Number.isFinite(v)) props.onCommit(Math.min(max, Math.max(min, v)));
              setTyping(null);
            }
          }}
        />
      ) : label !== undefined && (
        <div className={`w-knob-label${active || hover ? " is-value" : ""}`}>
          {active || hover ? text : label}
        </div>
      )}
    </div>
  );
}
