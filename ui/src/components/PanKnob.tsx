import { Knob } from "./Knob";
import { formatPan, parsePan } from "./scale";

export interface PanKnobProps {
  /** -1 (left) .. 1 (right). */
  value: number;
  label?: string;
  size?: number;
  disabled?: boolean;
  onChange?: (value: number) => void;
  onCommit: (value: number) => void;
}

/** Bipolar pan: arc from the centre, double-click centres, readout "L 32" / "C" / "R 100". */
export function PanKnob({ value, label, size = 26, disabled, onChange, onCommit }: PanKnobProps) {
  return (
    <Knob
      value={value}
      min={-1}
      max={1}
      default={0}
      unit="generic"
      bipolar
      size={size}
      label={label}
      format={formatPan}
      parse={parsePan}
      disabled={disabled}
      onChange={onChange}
      onCommit={onCommit}
    />
  );
}
