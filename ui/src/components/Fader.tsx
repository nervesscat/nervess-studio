import { useState } from "react";
import { dbToFader, FADER_MAX_DB, faderToDb, formatDb, parseDb, SILENT_DB } from "./scale";
import { TypedValue } from "./TypedValue";
import { useDragValue } from "./useDragValue";
import "./widgets.css";

export interface FaderProps {
  /** Gain in dB (the model's floor, -144, reads as -inf). */
  value: number;
  /** Track height in px (default 140). */
  height?: number;
  label?: string;
  disabled?: boolean;
  onChange?: (db: number) => void;
  onCommit: (db: number) => void;
}

const THUMB = 18;
const TICKS = [6, 0, -6, -12, -24, -40, -60];

/**
 * A vertical console fader on the dB curve: drag (Shift fine), wheel, double-click or
 * Alt-click → 0 dB; Ctrl-click, Enter or a double-click on the readout to type a value ("-6", "-inf").
 */
export function Fader({ value, height = 140, label, disabled, onChange, onCommit }: FaderProps) {
  const toDb = (n: number) => {
    const db = faderToDb(n);
    return Number.isFinite(db) ? db : SILENT_DB;
  };
  const { shown, active, bind } = useDragValue({
    value,
    toNorm: dbToFader,
    fromNorm: toDb,
    defaultValue: 0,
    onChange,
    onCommit,
    range: height - THUMB,
    step: 0.01,
    disabled,
  });
  const [typing, setTyping] = useState(false);
  const travel = height - THUMB;
  const y = (1 - dbToFader(shown)) * travel;
  const text = formatDb(shown);

  return (
    <div
      className={`w-fader${active ? " is-active" : ""}${disabled ? " is-disabled" : ""}`}
      title={label ? `${label}: ${text}` : text}
      data-hint={`${label ? `${label}: ` : ""}drag or wheel to change (Shift: fine) · double-click or Alt-click: 0 dB · Ctrl-click or Enter: type a value`}
    >
      <div
        className="w-fader-track"
        style={{ height }}
        tabIndex={disabled ? -1 : 0}
        role="slider"
        aria-label={label}
        aria-valuemin={SILENT_DB}
        aria-valuemax={6}
        aria-valuenow={shown}
        aria-valuetext={text}
        {...bind}
        onPointerDown={(e) => {
          if (!disabled && e.button === 0 && (e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            setTyping(true);
            return;
          }
          // Alt-click resets to unity, as double-click does.
          if (!disabled && e.button === 0 && e.altKey) {
            e.preventDefault();
            onChange?.(0);
            onCommit(0);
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
          bind.onKeyDown(e);
        }}
      >
        {TICKS.map((db) => (
          <div key={db} className={`w-fader-tick${db === 0 ? " is-unity" : ""}`} style={{ top: THUMB / 2 + (1 - dbToFader(db)) * travel }}>
            <span>{db > 0 ? `+${db}` : db}</span>
          </div>
        ))}
        <div className="w-fader-slot" />
        <div className="w-fader-thumb" style={{ top: y, height: THUMB }} />
      </div>
      {typing ? (
        <TypedValue
          className="w-fader-readout is-editing"
          label={label}
          text={text.replace(" dB", "")}
          onDone={(typed) => {
            const db = typed === null ? null : parseDb(typed);
            if (db !== null) onCommit(Math.min(FADER_MAX_DB, db));
            setTyping(false);
          }}
        />
      ) : (
        <div className="w-fader-readout" title="Double-click to type a value" onDoubleClick={() => !disabled && setTyping(true)}>
          {text.replace(" dB", "")}
        </div>
      )}
    </div>
  );
}
