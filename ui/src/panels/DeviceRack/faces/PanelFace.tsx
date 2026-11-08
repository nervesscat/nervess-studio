import type { ParamInfo } from "../../../api/types";
import { LearnParam, Segmented, Select, Slider, Toggle } from "../../../components";
import { groupParams } from "../helpers";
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
export function PanelFace({ info, value, set, setMany, usual, theme }: FaceProps & { theme?: FaceHint["theme"] }) {
  const control = (p: ParamInfo) => (
    <LearnParam key={p.id} param={p.id} altClick={p.unit !== "toggle" && p.unit !== "choice"}>
      {widget(p)}
    </LearnParam>
  );
  const widget = (p: ParamInfo) => {
    const v = value(p);
    if (p.unit === "toggle") {
      return (
        <div key={p.id} className="w-seg-wrap">
          <Toggle on={v >= 0.5} label={v >= 0.5 ? "On" : "Off"} wide title={p.name} onChange={(on) => set(p, on ? 1 : 0)} />
          <div className="w-param-label">{p.name}</div>
        </div>
      );
    }
    if (p.unit === "choice") {
      if (p.choices.length <= SEGMENT_MAX && p.choices.every((c) => c.length <= 5)) {
        return <Segmented key={p.id} value={v} options={p.choices} label={p.name} onChange={(i) => set(p, i)} />;
      }
      return (
        <div key={p.id} className="w-seg-wrap">
          <Select value={Math.round(v)} options={p.choices.map((label, i) => ({ value: i, label }))} title={p.name} onChange={(i) => set(p, i)} />
          <div className="w-param-label">{p.name}</div>
        </div>
      );
    }
    return <Slider key={p.id} value={v} min={p.min} max={p.max} default={p.default} unit={p.unit} label={p.name} usual={usual?.(p)} onCommit={(x) => set(p, x)} />;
  };

  return (
    <div className={`fx-face fx-panel${theme ? ` theme-${theme}` : ""}`}>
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
