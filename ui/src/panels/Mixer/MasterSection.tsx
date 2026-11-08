import { useRef } from "react";
import { meters } from "../../api/client";
import { fmtCorrelation, fmtLufs } from "../Meters/helpers";
import { Correlation, useReadouts } from "../Meters";
import { addReading, clearLog, emptyLog, fmtLu, integratedOf, rangeOf } from "./master";

const SLOTS = [
  { k: "lm", label: "M", title: "Momentary loudness (400 ms), LUFS" },
  { k: "ls", label: "S", title: "Short-term loudness (3 s), LUFS" },
  { k: "li", label: "I", title: "Integrated loudness since the reset, LUFS" },
  { k: "lra", label: "LRA", title: "Loudness range since the reset, LU" },
] as const;

/**
 * The console's master section, pinned beside the master strip: loudness (momentary,
 * short-term, and integrated and range since its own reset) and a correlation meter.
 */
export function MasterSection() {
  const log = useRef(emptyLog());
  const seen = useRef(0);
  const root = useReadouts((m) => {
    const l = m?.loudness;
    // Each frame counts once, however many animation frames show it.
    if (m && meters.at !== seen.current) {
      seen.current = meters.at;
      addReading(log.current, l?.momentary, l?.short_term);
    }
    return {
      lm: fmtLufs(l?.momentary),
      ls: fmtLufs(l?.short_term),
      li: fmtLufs(integratedOf(log.current)),
      lra: fmtLu(rangeOf(log.current)),
      corr: fmtCorrelation(m?.analysis?.correlation),
    };
  });
  return (
    <div className="mx-master-section" ref={root} data-testid="mixer-master-section">
      <div className="mx-ms-head">
        <span>Loudness</span>
        <button className="mx-ms-reset" title="Start the integrated loudness and range again" onClick={() => clearLog(log.current)}>
          Reset
        </button>
      </div>
      <div className="mx-ms-loud">
        {SLOTS.map((s) => (
          <div key={s.k} className="mx-ms-cell" title={s.title}>
            <span className="mx-ms-k">{s.label}</span>
            <span className="mx-ms-v" data-k={s.k}>
              —
            </span>
          </div>
        ))}
      </div>
      <div className="mx-ms-head">
        <span>Correlation</span>
        <span className="mx-ms-val" data-k="corr">
          —
        </span>
      </div>
      <Correlation />
      <div className="mx-ms-scale">
        <span>-1</span>
        <span>0</span>
        <span>+1</span>
      </div>
    </div>
  );
}
