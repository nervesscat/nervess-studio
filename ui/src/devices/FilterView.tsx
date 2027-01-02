import { useState } from "react";
import type { ParamInfo } from "../api/types";
import { clamp, formatValue, fromNorm, toNorm } from "../components";
import { FREQ_GRID, freqLabel, freqToX, linePath, logFreqs, xToFreq } from "./curves";
import { filterCurves, filterLayout, partDb, type FilterPart } from "./filters";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";

const W = 300;
const H = 96;
const TOP_DB = 24;
const BOTTOM_DB = -48;
const FREQS = logFreqs(160);
const fx = (hz: number) => freqToX(hz) * W;
const dbY = (db: number) => ((TOP_DB - clamp(db, BOTTOM_DB, TOP_DB)) / (TOP_DB - BOTTOM_DB)) * H;
const present = (ps: (ParamInfo | undefined)[]) => ps.filter((p): p is ParamInfo => !!p);

/**
 * A filter's response with each cutoff as a handle: drag sideways for cutoff, up and down for
 * resonance (Shift fine). Two filters in one device are drawn as the one curve they make, or
 * as two where each has its own side. Each gesture is one `set_params`.
 */
export function FilterView({ info, value, setMany }: DeviceViewProps) {
  const l = filterLayout(info.params)!;
  const d = useParamDrag(value, setMany);
  const [active, setActive] = useState<FilterPart["label"] | null>(null);
  const v = d.shown;
  const curves = filterCurves(l, v, FREQS).map((db) => linePath(FREQS.map((hz, i) => [fx(hz), dbY(db[i])])));
  const describe = (f: FilterPart) => present([f.cutoff, f.resonance]).map((p) => `${p.name} ${formatValue(v(p), p.unit, p.choices)}`).join(", ");
  const focused = l.parts.find((f) => f.label === active);

  const dragTo = (f: FilterPart) => (start: (p: ParamInfo) => number, dx: number, dy: number, fine: boolean) => {
    const k = fine ? 0.15 : 1;
    const out: Record<string, number> = { [f.cutoff.id]: clamp(xToFreq(freqToX(start(f.cutoff)) + (dx * k) / W), f.cutoff.min, f.cutoff.max) };
    if (f.resonance) out[f.resonance.id] = fromNorm(toNorm(start(f.resonance), f.resonance) - (dy * k) / H, f.resonance);
    return out;
  };

  return (
    <svg className="dv-graph dv-filter" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="group" aria-label={`${info.name} response`}>
      <rect className="dv-bg" width={W} height={H} rx={2} />
      {FREQ_GRID.map((hz) => (
        <g key={hz}>
          <line className={`dv-grid${hz === 100 || hz === 1000 || hz === 10_000 ? " is-major" : ""}`} x1={fx(hz)} x2={fx(hz)} y1={0} y2={H} />
          <text className="dv-axis" x={fx(hz) + 2} y={H - 3}>{freqLabel(hz)}</text>
        </g>
      ))}
      {[12, -12, -24, -36].map((g) => (
        <line key={g} className="dv-grid" x1={0} x2={W} y1={dbY(g)} y2={dbY(g)} />
      ))}
      <line className="dv-grid is-zero" x1={0} x2={W} y1={dbY(0)} y2={dbY(0)} />
      <path className="dv-fill" d={`${curves[0]}L${W} ${H}L0 ${H}Z`} />
      {curves[1] && <path className="dv-curve is-second" d={curves[1]} />}
      <path className="dv-curve" d={curves[0]} />
      {l.parts.map((f, i) => (
        <g
          key={f.label}
          className={`dv-handle${curves[1] && i ? " is-cut" : ""}`}
          transform={`translate(${clamp(fx(v(f.cutoff)), 6, W - 6).toFixed(1)} ${clamp(dbY(partDb(l, f, v, v(f.cutoff))), 6, H - 6).toFixed(1)})`}
          tabIndex={0}
          role="slider"
          aria-label={`${f.label && !f.fixed ? `Filter ${f.label}: ` : ""}${present([f.cutoff, f.resonance]).map((p) => p.name).join(" and ")}: ${describe(f)}`}
          aria-valuetext={describe(f)}
          onPointerEnter={() => setActive(f.label)}
          onPointerLeave={() => !d.dragging() && setActive(null)}
          onFocus={() => setActive(f.label)}
          onBlur={() => setActive(null)}
          onPointerDown={(e) => d.begin(e, present([f.cutoff, f.resonance]))}
          onPointerMove={(e) => d.move(e, dragTo(f))}
          onPointerUp={d.end}
          onPointerCancel={d.cancel}
          onDoubleClick={() => d.set(Object.fromEntries(present([f.cutoff, f.resonance]).map((p) => [p.id, p.default])))}
          onKeyDown={(e) => {
            const step = e.shiftKey ? 1 : 6;
            const mv = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
            if (!mv) return;
            e.preventDefault();
            e.stopPropagation();
            d.nudge(dragTo(f)(v, mv[0], mv[1], false));
          }}
        >
          <circle r={f.label ? 5.5 : 5} />
          {f.label && <text y={3}>{f.label}</text>}
          <title>{describe(f)}</title>
        </g>
      ))}
      {focused && (
        <text className="dv-readout" x={W - 4} y={10}>
          {`${focused.label ? `${focused.label}  ` : ""}${formatValue(v(focused.cutoff), focused.cutoff.unit)}${focused.resonance ? `  ${focused.fixed ? "Peak" : "Res"} ${formatValue(v(focused.resonance), focused.resonance.unit)}` : ""}`}
        </text>
      )}
    </svg>
  );
}
