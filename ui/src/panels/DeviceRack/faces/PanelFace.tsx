import { useRef } from "react";
import type { ParamInfo } from "../../../api/types";
import { LearnParam, Segmented, Select, Slider, Toggle, type ParamControlProps } from "../../../components";
import { groupParams } from "../helpers";
import { useLines } from "../lines";
import type { FaceHint } from "./detect";
import { EnvelopeEditor } from "./EnvelopeEditor";
import { findEnvelope } from "./envelope";
import type { FaceProps } from "./types";

/** Short choices become a row of buttons; longer ones a menu. */
const SEGMENT_MAX = 4;

/**
 * A synth front panel built from the param groups: one section per group, continuous params as
 * vertical sliders, switches as buttons, a drawn envelope over each ADSR section. The theme
 * only colours it after the hardware the device is styled on.
 */
export function PanelFace({ info, value, set, setMany, usual, control: rackControl, theme }: FaceProps & { theme?: FaceHint["theme"] }) {
  const panel = useRef<HTMLDivElement>(null);
  const width = useLines(panel, info.kind);
  const control = (p: ParamInfo) => rackControl?.(p, undefined, draw) ?? draw({ param: p, value: value(p), usual: usual?.(p), onCommit: (v) => set(p, v) });
  const draw = (c: ParamControlProps) => (
    <LearnParam key={c.param.id} param={c.param.id} altClick={c.param.unit !== "toggle" && c.param.unit !== "choice"}>
      {widget(c)}
    </LearnParam>
  );
  const widget = ({ param: p, value: v, automated, title, usual: u, onChange, onCommit }: ParamControlProps) => {
    const wrap = `w-seg-wrap${automated ? " is-automated" : ""}`;
    if (p.unit === "toggle") {
      return (
        <div key={p.id} className={wrap} title={title}>
          <Toggle on={v >= 0.5} label={v >= 0.5 ? "On" : "Off"} wide title={title ?? p.name} onChange={(on) => onCommit(on ? 1 : 0)} />
          <div className="w-param-label">{p.name}</div>
        </div>
      );
    }
    if (p.unit === "choice") {
      if (p.choices.length <= SEGMENT_MAX && p.choices.every((c) => c.length <= 5)) {
        return <Segmented key={p.id} value={v} options={p.choices} label={p.name} automated={automated} title={title} onChange={onCommit} />;
      }
      return (
        <div key={p.id} className={wrap} title={title}>
          <Select value={Math.round(v)} options={p.choices.map((label, i) => ({ value: i, label }))} title={title ?? p.name} onChange={onCommit} />
          <div className="w-param-label">{p.name}</div>
        </div>
      );
    }
    return <Slider key={p.id} value={v} min={p.min} max={p.max} default={p.default} unit={p.unit} label={p.name} usual={u} automated={automated} title={title} onChange={onChange} onCommit={onCommit} />;
  };

  return (
    <div ref={panel} style={{ width }} className={`fx-face fx-panel${width ? " is-wrapped" : ""}${theme ? ` theme-${theme}` : ""}`}>
      {groupParams(info.params).map((g, i) => {
        const env = findEnvelope(g.params);
        return (
          <section key={g.name || "_"} className="fx-panel-section" style={{ ["--section" as string]: i }}>
            <div className="fx-panel-name">{g.name || "Output"}</div>
            {env && <EnvelopeEditor env={env} value={value} onCommit={setMany} label={`${g.name || info.name} envelope`} height={34} seg={24} />}
            <div className="fx-panel-controls">{g.params.map(control)}</div>
          </section>
        );
      })}
    </div>
  );
}
