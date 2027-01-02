import type { ParamInfo } from "../api/types";
import { clamp, formatValue } from "../components";
import { useTempoHere } from "../lib/tempoHere";
import { delayLayout, delayTaps, echoModeOf, headsOf, niceSpan, tapeTaps, timeEdit, timeMs, toDb, type Tap } from "./echoes";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";

const W = 260;
const H = 96;
const PAD = 8;
const MID = H / 2;
const FLOOR_DB = -48;
/** Sideways this far doubles (or halves) the time. */
const OCTAVE_PX = 60;
const tapH = (db: number) => (1 - clamp(db, FLOOR_DB, 0) / FLOOR_DB) * (MID - 6);

/**
 * The dry hit and the echoes that follow on a time axis, left above the line and right below,
 * each repeat lower by the feedback (dB) and all of them as faint as the mix. The handle sits
 * on the first echo: sideways for time (the division when synced), up and down for feedback.
 */
export function DelayView({ info, value, setMany }: DeviceViewProps) {
  const l = delayLayout(info.params)!;
  const { bpm } = useTempoHere();
  const d = useParamDrag(value, setMany);
  const v = d.shown;
  const synced = !!(l.sync && l.division && v(l.sync) >= 0.5);
  const time = timeMs(l.time, v, bpm, l.sync, l.division);
  // A tape's heads are multiples of the first one's distance; its division is the last one's.
  const heads = l.heads ? headsOf(l.heads.choices[Math.round(v(l.heads))] ?? "") ?? [1] : null;
  const head1 = heads && synced ? time / Math.max(...heads) : time;
  /** The first echo. */
  const ms = heads ? head1 * Math.min(...heads) : time;
  const offset = l.offset ? v(l.offset) : 0;
  const fb = v(l.feedback);
  const mode = echoModeOf(l.mode ? l.mode.choices[Math.round(v(l.mode))] : undefined);
  const mix = l.mix ? v(l.mix) : 0.5;
  const span = niceSpan(Math.max(50, Math.max(heads ? head1 * Math.max(...heads) : ms, ms * (1 + offset)) * 4.5));
  const x = (t: number) => PAD + (t / span) * (W - 2 * PAD);
  const taps = heads ? tapeTaps(heads, head1, fb, l.width ? v(l.width) : 1, span) : delayTaps(mode, ms, offset, fb, span);
  const params = [l.time, l.division, l.feedback].filter((p): p is ParamInfo => !!p);
  const timeText = synced ? `${l.division!.choices[Math.round(v(l.division!))]} (${formatValue(time, "ms")})` : formatValue(time, "ms");
  const describe = `${heads ? l.time.name : "Time"} ${timeText}, ${l.feedback.name} ${formatValue(fb, l.feedback.unit, l.feedback.choices)}`;

  const dragTo = (start: (p: ParamInfo) => number, dx: number, dy: number, fine: boolean) => {
    const f = fine ? 0.15 : 1;
    const fp = l.feedback;
    const t0 = timeMs(l.time, start, bpm, l.sync, l.division);
    const db = Math.max(toDb(start(fp)), FLOOR_DB) - (dy * f * -FLOOR_DB) / (MID - 6);
    return {
      ...timeEdit(t0 * Math.pow(2, (dx * f) / OCTAVE_PX), l.time, start, bpm, l.sync, l.division),
      [fp.id]: clamp(db <= FLOOR_DB + 0.5 ? 0 : Math.pow(10, db / 20), fp.min, fp.max),
    };
  };

  const bar = (t: Tap, i: number) => {
    const h = tapH(toDb(t.gain));
    const up = t.side !== "R", down = t.side !== "L";
    return (
      <g key={i} className={`dv-tap is-${t.side.toLowerCase()}`}>
        <line x1={x(t.ms)} x2={x(t.ms)} y1={up ? MID - h : MID} y2={down ? MID + h : MID} />
      </g>
    );
  };

  const hx = x(ms);
  const hy = MID - tapH(toDb(fb));
  return (
    <svg className="dv-graph dv-delay" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="group" aria-label={`${info.name} echoes`}>
      <rect className="dv-bg" width={W} height={H} rx={2} />
      {[1, 2, 3, 4].map((i) => (
        <g key={i}>
          <line className="dv-grid" x1={x((span * i) / 5)} x2={x((span * i) / 5)} y1={0} y2={H} />
          <text className="dv-axis" x={x((span * i) / 5) + 2} y={H - 3}>{formatValue((span * i) / 5, "ms")}</text>
        </g>
      ))}
      <line className="dv-grid is-zero" x1={0} x2={W} y1={MID} y2={MID} />
      <text className="dv-axis" x={W - PAD} y={9} textAnchor="end">{mode === "mono" ? "MONO" : "L"}</text>
      {mode !== "mono" && <text className="dv-axis" x={W - PAD} y={H - 12} textAnchor="end">R</text>}
      <line className="dv-tap-dry" x1={x(0)} x2={x(0)} y1={6} y2={H - 6} style={{ opacity: 1 - 0.7 * mix }} />
      <g style={{ opacity: 0.25 + 0.75 * mix }}>{taps.map(bar)}</g>
      <line className="dv-thresh" x1={hx} x2={W - PAD} y1={hy} y2={hy} />
      <g
        className="dv-handle"
        transform={`translate(${hx.toFixed(1)} ${hy.toFixed(1)})`}
        tabIndex={0}
        role="slider"
        aria-label={`Time and feedback: ${describe}`}
        aria-valuetext={describe}
        onPointerDown={(e) => d.begin(e, params)}
        onPointerMove={(e) => d.move(e, dragTo)}
        onPointerUp={d.end}
        onPointerCancel={d.cancel}
        onDoubleClick={() => d.set(Object.fromEntries(params.map((p) => [p.id, p.default])))}
        onKeyDown={(e) => {
          const step = e.shiftKey ? 2 : 12;
          const mv = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
          if (!mv) return;
          e.preventDefault();
          e.stopPropagation();
          // A synced step must reach the next division, so it moves a whole one at a time.
          const k = synced && mv[0] ? Math.sign(mv[0]) * OCTAVE_PX * 0.5 : mv[0];
          d.nudge(dragTo(v, k, mv[1], false));
        }}
      >
        <circle r={5} />
        <title>{describe}</title>
      </g>
      <text className="dv-readout" x={W - PAD - (mode === "mono" ? 26 : 12)} y={10}>{timeText}</text>
    </svg>
  );
}
