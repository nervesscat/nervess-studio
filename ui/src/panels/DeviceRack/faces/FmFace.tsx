import { useState } from "react";
import type { ParamInfo } from "../../../api/types";
import { ParamControl, Select, toNorm } from "../../../components";
import { AlgorithmDiagram } from "./AlgorithmDiagram";
import { parseAlgorithm } from "./algorithm";
import { EnvelopeEditor } from "./EnvelopeEditor";
import { envelopeParams, findEnvelope } from "./envelope";
import { fmLayout } from "./detect";
import type { FaceProps } from "./types";

/**
 * FM synths: the algorithm as a diagram (when its labels say how operators connect), then one
 * strip per operator with its envelope drawn and draggable and its other params as knobs.
 */
export function FmFace({ info, value, set, setMany, usual, control: rackControl }: FaceProps) {
  const fm = fmLayout(info.params)!;
  const [selected, setSelected] = useState<number | null>(null);
  const algoIndex = fm.algorithm ? Math.round(value(fm.algorithm)) : 0;
  const algo = fm.algorithm ? parseAlgorithm(fm.algorithm.choices[algoIndex] ?? "") : null;
  const levels = Object.fromEntries(fm.ops.map((o) => [o.op, o.level ? toNorm(value(o.level), o.level) : 1]));
  const top = Math.max(...fm.ops.map((o) => o.op));
  const carriers = new Set(algo?.carriers ?? []);

  const control = (p: ParamInfo, size = 26) => rackControl?.(p, size) ?? <ParamControl key={p.id} param={p} value={value(p)} size={size} usual={usual?.(p)} onCommit={(v) => set(p, v)} />;

  return (
    <div className="fx-face fx-fm">
      <div className="fx-fm-global">
        {fm.algorithm && (
          <div className="fx-fm-algo">
            <Select
              value={algoIndex}
              options={fm.algorithm.choices.map((label, i) => ({ value: i, label }))}
              onChange={(v) => set(fm.algorithm!, v)}
              title="Algorithm"
            />
            {algo ? (
              <AlgorithmDiagram
                algorithm={algo}
                levels={levels}
                feedbackOp={fm.feedback ? top : undefined}
                feedback={fm.feedback ? value(fm.feedback) : 0}
                selected={selected}
                onSelect={(op) => setSelected((s) => (s === op ? null : op))}
              />
            ) : (
              <div className="fx-fm-algo-num">Algorithm {fm.algorithm.choices[algoIndex]}</div>
            )}
          </div>
        )}
        <div className="fx-fm-globals">{fm.globals.map((p) => control(p, 24))}</div>
      </div>
      <div className={`fx-fm-ops${fm.ops.length > 4 ? " is-many" : ""}`}>
        {fm.ops.map((o) => {
          const env = findEnvelope(o.params);
          const covered = new Set(env ? envelopeParams(env).map((p) => p.id) : []);
          const rest = o.params.filter((p) => !covered.has(p.id));
          const role = algo ? (carriers.has(o.op) ? "carrier" : "mod") : "";
          return (
            <div key={o.op} className={`fx-fm-op${selected === o.op ? " is-selected" : ""}${role ? ` is-${role}` : ""}`} onClick={() => setSelected(o.op)}>
              <div className="fx-fm-op-head">
                <span className="fx-fm-op-num">{o.op}</span>
                <span>{o.name}</span>
                {role && <span className="fx-fm-op-role">{role === "carrier" ? "carrier" : "modulator"}</span>}
              </div>
              {env && (
                <>
                  <EnvelopeEditor env={env} value={value} seg={50} label={`${o.name} envelope`} onCommit={setMany} />
                  <div className="fx-fm-env-knobs">{envelopeParams(env).map((p) => control(p, 20))}</div>
                </>
              )}
              <div className="fx-fm-op-knobs">{rest.map((p) => control(p, 24))}</div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
