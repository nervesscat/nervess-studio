import type { ParamInfo } from "../api/types";
import { Knob } from "./Knob";
import { LearnParam } from "./Learnable";
import { Select } from "./Select";
import { Toggle } from "./Toggle";
import "./widgets.css";

export interface ParamControlProps {
  param: ParamInfo;
  value: number;
  size?: number;
  disabled?: boolean;
  /** Driven by an automation lane: marked, with `title` saying so. */
  automated?: boolean;
  title?: string;
  onChange?: (value: number) => void;
  onCommit: (value: number) => void;
  /** The value the human usually settles on (knobs show it as a tick). */
  usual?: number;
}

/** The right widget for a device parameter, from its `ParamInfo` alone (MIDI-learnable in the rack). */
export function ParamControl(props: ParamControlProps) {
  return (
    <LearnParam param={props.param.id} altClick={props.param.unit !== "toggle" && props.param.unit !== "choice"}>
      <ParamWidget {...props} />
    </LearnParam>
  );
}

function ParamWidget({ param: p, value, size, disabled, automated, title, onChange, onCommit, usual }: ParamControlProps) {
  if (p.unit === "toggle") {
    return (
      <div className={`w-param w-param-toggle${automated ? " is-automated" : ""}`} title={title ?? p.name}>
        <Toggle on={value >= 0.5} label={value >= 0.5 ? "On" : "Off"} wide disabled={disabled} onChange={(on) => onCommit(on ? 1 : 0)} />
        <div className="w-param-label">{p.name}</div>
      </div>
    );
  }
  if (p.unit === "choice") {
    return (
      <div className={`w-param w-param-choice${automated ? " is-automated" : ""}`} title={title ?? p.name}>
        <Select
          value={Math.round(value)}
          options={p.choices.map((label, i) => ({ value: i, label }))}
          label={p.name}
          disabled={disabled}
          onChange={onCommit}
        />
        <div className="w-param-label">{p.name}</div>
      </div>
    );
  }
  return (
    <Knob
      value={value}
      min={p.min}
      max={p.max}
      default={p.default}
      unit={p.unit}
      choices={p.choices}
      label={p.name}
      size={size}
      disabled={disabled}
      automated={automated}
      title={title}
      onChange={onChange}
      onCommit={onCommit}
      usual={usual}
    />
  );
}
