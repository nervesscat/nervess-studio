import type { ParamInfo } from "../api/types";
import { clamp, formatValue } from "../components";
import { useStudio } from "../store";
import { linePath } from "./curves";
import { earlyTimes, niceSpan, reverbDb, reverbLayout, timeEdit, timeMs, toDb } from "./echoes";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";

const W = 260;
const H = 96;
const PAD = 8;
const FLOOR_DB = -66;
const dbY = (db: number) => 6 + (clamp(db, FLOOR_DB, 0) / FLOOR_DB) * (H - 18);
/** Sideways this far doubles (or halves) the decay. */
const OCTAVE_PX = 60;

/**
 * The hit, the predelay gap, early reflections and the tail falling 60 dB over the decay time
 * (RT60), against time. Handles: the tail's start for predelay (its division when synced) and
 * its end for decay, both sideways (Shift fine).
 */
export function ReverbView({ info, value, setMany }: DeviceViewProps) {
  const l = reverbLayout(info.params)!;
  const bpm = useStudio((s) => s.project?.tempo_bpm ?? 120);
  const d = useParamDrag(value, setMany);
  const v = d.shown;
  const pre = l.predelay ? timeMs(l.predelay, v, bpm, l.sync, l.division) : 0;
  const decay = v(l.decay);
  const mix = l.mix ? v(l.mix) : 0.5;
  const span = niceSpan((pre + decay * 1000) * 1.15);
  const msPerPx = span / (W - 2 * PAD);
  const x = (t: number) => PAD + t / msPerPx;
  const end = pre + decay * 1000;
  const pts: [number, number][] = [[x(pre), dbY(FLOOR_DB)], [x(pre), dbY(0)], [x(end), dbY(-60)], [x(span), dbY(reverbDb(span, pre, decay))]];
  const fillPath = `${linePath(pts)}L${x(span).toFixed(1)} ${dbY(FLOOR_DB).toFixed(1)}Z`;
  const early = l.early ? v(l.early) : 0;
  const size = l.size ? v(l.size) : 0.5;
  const synced = !!(l.predelay && l.sync && l.division && v(l.sync) >= 0.5);
  const preText = synced ? `${l.division!.choices[Math.round(v(l.division!))]} (${formatValue(pre, "ms")})` : formatValue(pre, "ms");

  const preParams = [l.predelay, l.division].filter((p): p is ParamInfo => !!p);
  const preDrag = (start: (p: ParamInfo) => number, dx: number, _dy: number, fine: boolean) =>
    timeEdit(timeMs(l.predelay!, start, bpm, l.sync, l.division) + dx * (fine ? 0.15 : 1) * msPerPx, l.predelay!, start, bpm, l.sync, l.division);
  const decayDrag = (start: (p: ParamInfo) => number, dx: number, _dy: number, fine: boolean) => ({
    [l.decay.id]: clamp(start(l.decay) * Math.pow(2, (dx * (fine ? 0.15 : 1)) / OCTAVE_PX), l.decay.min, l.decay.max),
  });

  const handle = (key: string, hx: number, hy: number, params: ParamInfo[], text: string, drag: typeof decayDrag, step: number) => (
    <g
      key={key}
      className="dv-handle"
      transform={`translate(${hx.toFixed(1)} ${hy.toFixed(1)})`}
      tabIndex={0}
      role="slider"
      aria-label={text}
      aria-valuetext={text}
      onPointerDown={(e) => d.begin(e, params)}
      onPointerMove={(e) => d.move(e, drag)}
      onPointerUp={d.end}
      onPointerCancel={d.cancel}
      onDoubleClick={() => d.set(Object.fromEntries(params.map((p) => [p.id, p.default])))}
      onKeyDown={(e) => {
        const dir = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
        if (!dir) return;
        e.preventDefault();
        e.stopPropagation();
        d.nudge(drag(v, dir * (e.shiftKey ? step / 4 : step), 0, false));
      }}
    >
      <circle r={5} />
      <title>{text}</title>
    </g>
  );

  return (
    <svg className="dv-graph dv-reverb" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="group" aria-label={`${info.name} decay`}>
      <rect className="dv-bg" width={W} height={H} rx={2} />
      {[1, 2, 3, 4].map((i) => (
        <g key={i}>
          <line className="dv-grid" x1={x((span * i) / 5)} x2={x((span * i) / 5)} y1={0} y2={H} />
          <text className="dv-axis" x={x((span * i) / 5) + 2} y={H - 3}>{formatValue((span * i) / 5, "ms")}</text>
        </g>
      ))}
      {[-20, -40, -60].map((db) => (
        <line key={db} className={`dv-grid${db === -60 ? " is-zero" : ""}`} x1={0} x2={W} y1={dbY(db)} y2={dbY(db)} />
      ))}
      <text className="dv-axis" x={W - PAD} y={dbY(-60) - 2} textAnchor="end">-60 dB</text>
      <line className="dv-tap-dry" x1={x(0)} x2={x(0)} y1={dbY(0)} y2={dbY(FLOOR_DB)} style={{ opacity: 1 - 0.7 * mix }} />
      <g style={{ opacity: 0.35 + 0.65 * mix }}>
        <path className="dv-fill" d={fillPath} />
        <path className="dv-curve" d={linePath(pts.slice(1))} />
        {early > 0 &&
          earlyTimes(size).map((t, i) => (
            <line key={i} className="dv-tap is-early" x1={x(pre + t)} x2={x(pre + t)} y1={dbY(FLOOR_DB)} y2={dbY(toDb(early, FLOOR_DB) - 1.5 * i)} />
          ))}
      </g>
      {l.predelay && handle("pre", x(pre), dbY(0), preParams, `${l.predelay.name} ${preText}`, preDrag, 12)}
      {handle("decay", x(end), dbY(-60), [l.decay], `${l.decay.name} ${formatValue(decay, l.decay.unit)}`, decayDrag, 12)}
      {/* At the right: at the left it lay under the predelay's handle. */}
      <text className="dv-readout" x={W - PAD} y={10}>
        {l.predelay ? `${l.predelay.name} ${preText} · ` : ""}{l.decay.name} {formatValue(decay, l.decay.unit)}
      </text>
    </svg>
  );
}
