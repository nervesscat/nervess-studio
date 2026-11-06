import { Knob } from "./Knob";
import { formatPan, parsePan } from "./scale";

export interface PanKnobProps {
  /** -1 (left) .. 1 (right). */
  value: number;
  label?: string;
  /** The accessible name when it differs from the visible label (or there is none). */
  ariaLabel?: string;
  size?: number;
  disabled?: boolean;
  onChange?: (value: number) => void;
  onCommit: (value: number) => void;
}

/** Bipolar pan: arc from the centre, double-click or Alt-click centres, readout "L 32" / "C" / "R 100". */
export function PanKnob({ value, label, ariaLabel, size = 26, disabled, onChange, onCommit }: PanKnobProps) {
  // Alt-click on the dial centres (Ctrl/Cmd-click stays the knob's "type a value").
  const centre = (e: React.PointerEvent) => {
    if (disabled || e.button !== 0 || !e.altKey || !(e.target as Element).closest?.('[role="slider"]')) return;
    e.preventDefault();
    e.stopPropagation();
    onChange?.(0);
    onCommit(0);
  };
  return (
    <span className="w-pan" style={{ display: "contents" }} onPointerDownCapture={centre}>
      <Knob
        value={value}
        min={-1}
        max={1}
        default={0}
        unit="generic"
        bipolar
        size={size}
        label={label}
        ariaLabel={ariaLabel}
        format={formatPan}
        parse={parsePan}
        disabled={disabled}
        onChange={onChange}
        onCommit={onCommit}
      />
    </span>
  );
}
