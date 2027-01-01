import { useState } from "react";
import type { Unit } from "../api/types";
import { formatValue, fromNorm, parseValue, toNorm, type ScaleParam } from "./scale";
import { TypedValue } from "./TypedValue";
import { useDragValue } from "./useDragValue";
import "./widgets.css";

export interface SliderProps {
  value: number;
  min: number;
  max: number;
  default: number;
  unit: Unit;
  label?: string;
  /** Track height in px (default 64). */
  height?: number;
  disabled?: boolean;
  onChange?: (value: number) => void;
  onCommit: (value: number) => void;
  /** Where the human usually leaves it (a tick beside the track; U jumps there). */
  usual?: number;
  /** Driven by an automation lane: marked, with `title` saying so. */
  automated?: boolean;
  title?: string;
}

const CAP = 8;

/**
 * A vertical slider in the manner of a synth's front panel: drag (Shift fine), wheel, arrows,
 * double-click to default; Ctrl-click, Enter or a double-click on the readout to type a value.
 * Same scale as a knob for the same param.
 */
export function Slider({ value, min, max, default: def, unit, label, height = 64, disabled, onChange, onCommit, usual, automated, title: said }: SliderProps) {
  const p: ScaleParam = { min, max, default: def, unit };
  const { shown, active, bind } = useDragValue({
    value,
    toNorm: (v) => toNorm(v, p),
    fromNorm: (n) => fromNorm(n, p),
    defaultValue: def,
    onChange,
    onCommit,
    range: height - CAP,
    step: 0.01,
    disabled,
  });
  const [typing, setTyping] = useState(false);
  const n = toNorm(shown, p);
  const text = formatValue(shown, unit);
  const u = usual !== undefined && Number.isFinite(usual) ? Math.min(max, Math.max(min, usual)) : undefined;
  const title = (said ?? (label ? `${label}: ${text}` : text)) + (u !== undefined ? ` (you usually: ${formatValue(u, unit)}; U to go there)` : "");
  return (
    <div
      className={`w-slider${active ? " is-active" : ""}${disabled ? " is-disabled" : ""}${automated ? " is-automated" : ""}`}
      title={title}
      data-hint={`${label ? `${label}: ` : ""}drag or wheel to change (Shift: fine) · double-click: default · Ctrl-click or Enter: type a value${u !== undefined ? " · U: where you usually leave it" : ""}`}
    >
      <div
        className="w-slider-track"
        style={{ height }}
        tabIndex={disabled ? -1 : 0}
        role="slider"
        aria-label={label}
        aria-valuemin={min}
        aria-valuemax={max}
        aria-valuenow={shown}
        aria-valuetext={text}
        {...bind}
        onPointerDown={(e) => {
          if ((e.ctrlKey || e.metaKey) && !disabled) {
            e.preventDefault();
            setTyping(true);
            return;
          }
          bind.onPointerDown(e);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !disabled) {
            e.preventDefault();
            setTyping(true);
            return;
          }
          if ((e.key === "u" || e.key === "U") && u !== undefined && !disabled && !e.ctrlKey && !e.metaKey && !e.altKey) {
            e.preventDefault();
            e.stopPropagation();
            onCommit(u);
            return;
          }
          bind.onKeyDown(e);
        }}
      >
        {u !== undefined && <div className="w-slider-usual" style={{ bottom: `calc(${toNorm(u, p) * 100}% - 1px)` }} />}
        <div className="w-slider-fill" style={{ height: `${n * 100}%` }} />
        <div className="w-slider-cap" style={{ bottom: `calc(${n * 100}% - ${(n * CAP).toFixed(1)}px)` }} />
      </div>
      <div className={`w-slider-value${typing ? " is-typing" : ""}`} onDoubleClick={() => !disabled && setTyping(true)}>
        {text}
        {typing && (
          <TypedValue
            className="w-slider-input"
            label={label}
            text={text}
            onDone={(typed) => {
              const v = typed === null ? null : parseValue(typed, p, shown);
              if (v !== null) onCommit(v);
              setTyping(false);
            }}
          />
        )}
      </div>
      {label && <div className="w-param-label">{label}</div>}
    </div>
  );
}
