import { useState } from "react";
import type { ParamInfo } from "../api/types";
import { clamp, formatValue, fromNorm, toNorm } from "../components";
import { FREQ_GRID, freqLabel, freqToX, linePath, logFreqs, svfDb, svfModeOf, xToFreq } from "./curves";
import { filterLayout } from "./layouts";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";

const W = 300;
const H = 96;
const TOP_DB = 24;
const BOTTOM_DB = -48;
const FREQS = logFreqs(160);
const fx = (hz: number) => freqToX(hz) * W;
const dbY = (db: number) => ((TOP_DB - clamp(db, BOTTOM_DB, TOP_DB)) / (TOP_DB - BOTTOM_DB)) * H;

/** Resonance 0..1 → the state-variable filter's damping, as fx.filter sets it. */
export const dampingOf = (res: number): number => 2 - 1.98 * clamp(res, 0, 1);

/** The response a filter's Mode / Slope / Cutoff / Resonance give (dB at each frequency). */
export function filterResponse(mode: string, steep: boolean, cutoff: number, res: number, freqs: readonly number[]): number[] {
  const m = svfModeOf(mode);
  const k = dampingOf(res);
  return freqs.map((f) => {
    if (steep && (m === "low" || m === "high")) return svfDb(m, f, cutoff, 2) + svfDb(m, f, cutoff, k);
    return svfDb(m, f, cutoff, k);
  });
}

/**
 * A filter's response with the cutoff as a handle: drag sideways for cutoff, up and down for
 * resonance (Shift fine). Each gesture is one `set_params`.
 */
export function FilterView({ info, value, setMany }: DeviceViewProps) {
  const f = filterLayout(info.params)!;
  const d = useParamDrag(value, setMany);
  const [active, setActive] = useState(false);
  const v = d.shown;
  const cutoff = v(f.cutoff);
  const res = f.resonance ? toNorm(v(f.resonance), f.resonance) : 0.3;
  const mode = f.mode ? f.mode.choices[Math.round(v(f.mode))] ?? "" : "low";
  const steep = !!f.slope && Math.round(v(f.slope)) >= 1;
  const db = filterResponse(mode, steep, cutoff, res, FREQS);
  const path = linePath(FREQS.map((hz, i) => [fx(hz), dbY(db[i])]));
  const peakY = dbY(filterResponse(mode, steep, cutoff, res, [cutoff])[0]);
  const describe = [f.cutoff, f.resonance].filter((p): p is ParamInfo => !!p).map((p) => `${p.name} ${formatValue(v(p), p.unit, p.choices)}`).join(", ");

  const dragTo = (start: (p: ParamInfo) => number, dx: number, dy: number, fine: boolean) => {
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
      <path className="dv-fill" d={`${path}L${W} ${H}L0 ${H}Z`} />
      <path className="dv-curve" d={path} />
      <g
        className="dv-handle"
        transform={`translate(${fx(cutoff).toFixed(1)} ${clamp(peakY, 6, H - 6).toFixed(1)})`}
        tabIndex={0}
        role="slider"
        aria-label={`Cutoff and resonance: ${describe}`}
        aria-valuetext={describe}
        onPointerEnter={() => setActive(true)}
        onPointerLeave={() => !d.dragging() && setActive(false)}
        onFocus={() => setActive(true)}
        onBlur={() => setActive(false)}
        onPointerDown={(e) => d.begin(e, [f.cutoff, f.resonance].filter((p): p is ParamInfo => !!p))}
        onPointerMove={(e) => d.move(e, dragTo)}
        onPointerUp={d.end}
        onPointerCancel={d.cancel}
        onDoubleClick={() => d.set(Object.fromEntries([f.cutoff, f.resonance].filter((p): p is ParamInfo => !!p).map((p) => [p.id, p.default])))}
        onKeyDown={(e) => {
          const step = e.shiftKey ? 1 : 6;
          const mv = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
          if (!mv) return;
          e.preventDefault();
          e.stopPropagation();
          d.nudge(dragTo(v, mv[0], mv[1], false));
        }}
      >
        <circle r={5} />
        <title>{describe}</title>
      </g>
      {active && (
        <text className="dv-readout" x={W - 4} y={10}>
          {`${formatValue(cutoff, f.cutoff.unit)}${f.resonance ? `  Res ${formatValue(v(f.resonance), f.resonance.unit)}` : ""}`}
        </text>
      )}
    </svg>
  );
}
