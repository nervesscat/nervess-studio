import type { Unit } from "../api/types";
import { formatValue, fromNorm, toNorm, type ScaleParam } from "./scale";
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
}

const CAP = 8;

/**
 * A vertical slider in the manner of a synth's front panel: drag (Shift fine), wheel, arrows,
 * double-click to default. Same scale as a knob for the same param.
 */
export function Slider({ value, min, max, default: def, unit, label, height = 64, disabled, onChange, onCommit }: SliderProps) {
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
  const n = toNorm(shown, p);
  const text = formatValue(shown, unit);
  return (
    <div className={`w-slider${active ? " is-active" : ""}${disabled ? " is-disabled" : ""}`} title={label ? `${label}: ${text}` : text}>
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
      >
        <div className="w-slider-fill" style={{ height: `${n * 100}%` }} />
        <div className="w-slider-cap" style={{ bottom: `calc(${n * 100}% - ${(n * CAP).toFixed(1)}px)` }} />
      </div>
      <div className="w-slider-value">{text}</div>
      {label && <div className="w-param-label">{label}</div>}
    </div>
  );
}
