import type { ParamInfo } from "../api/types";
import { clamp, formatValue } from "../components";
import { linePath } from "./curves";
import { GrMeter } from "./GrMeter";
import { compLayout, compOut, makeupDb } from "./layouts";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";
import { useWheel } from "./useWheel";

const S = 112;
const LO = -60;
const RATIO_PX = 60;
const px = (db: number) => ((clamp(db, LO, 0) - LO) / -LO) * S;
const py = (db: number) => S - px(db);

/**
 * Input → output level with the threshold as a handle: drag sideways for threshold, up and down
 * for ratio (Shift fine), wheel for knee. Beside it, how far the curve moves a signal at three
 * levels, and the makeup that follows.
 */
export function CompressorView({ device, info, value, setMany }: DeviceViewProps) {
  const c = compLayout(info.params)!;
  const d = useParamDrag(value, setMany);
  const v = d.shown;
  const t = v(c.threshold), r = v(c.ratio), k = c.knee ? v(c.knee) : 0;
  const makeup = makeupDb(c, v);
  const out = (inDb: number) => compOut(c, v, inDb);
  const pts: [number, number][] = [];
  for (let i = 0; i <= 120; i++) {
    const inDb = LO + (i / 120) * -LO;
    pts.push([px(inDb), py(out(inDb) + makeup)]);
  }
  const describe = [c.threshold, c.ratio, c.knee].filter((p): p is ParamInfo => !!p).map((p) => `${p.name} ${formatValue(v(p), p.unit, p.choices)}`).join(", ");

  const dragTo = (start: (p: ParamInfo) => number, dx: number, dy: number, fine: boolean) => {
    const f = fine ? 0.15 : 1;
    const th = c.threshold;
    const ra = c.ratio;
    // Ratio moves on a log scale: up a handle's height doubles it.
    return {
      [th.id]: clamp(start(th) + (dx * f * -LO) / S, th.min, th.max),
      [ra.id]: clamp(start(ra) * Math.pow(2, (-dy * f) / RATIO_PX), ra.min, ra.max),
    };
  };

  // The wheel over the curve sets the knee (and keeps the rack from scrolling).
  const wheelRef = useWheel<SVGSVGElement>((dir, fine) => {
    const kn = c.knee;
    if (kn) d.nudge({ [kn.id]: clamp(v(kn) + dir * (fine ? 0.25 : 1), kn.min, kn.max) });
  }, () => !!c.knee);

  // Where it works: an expander on the quiet, a compressor on the loud.
  const GR_LEVELS = c.direction ? [-30, -45, -60] : [-6, -12, -18];
  const ty = py(out(t) + makeup);
  return (
    <div className="dv-row">
      <svg ref={wheelRef} className="dv-graph dv-comp" width={S} height={S} viewBox={`0 0 ${S} ${S}`} role="group" aria-label={`${info.name} transfer curve`}>
        <rect className="dv-bg" width={S} height={S} rx={2} />
        {[-48, -36, -24, -12].map((db) => (
          <g key={db}>
            <line className="dv-grid" x1={px(db)} x2={px(db)} y1={0} y2={S} />
            <line className="dv-grid" x1={0} x2={S} y1={py(db)} y2={py(db)} />
            <text className="dv-axis" x={px(db) + 2} y={S - 3}>{db}</text>
          </g>
        ))}
        <line className="dv-grid is-zero" x1={0} y1={S} x2={S} y2={0} />
        {k > 0 && <rect className="dv-knee" x={px(t - k / 2)} width={px(t + k / 2) - px(t - k / 2)} y={0} height={S} />}
        <line className="dv-thresh" x1={px(t)} x2={px(t)} y1={0} y2={S} />
        <path className="dv-curve" d={linePath(pts)} />
        <g
          className="dv-handle"
          transform={`translate(${px(t).toFixed(1)} ${clamp(ty, 4, S - 4).toFixed(1)})`}
          tabIndex={0}
          role="slider"
          aria-label={`Threshold and ratio: ${describe}`}
          aria-valuetext={describe}
          onPointerDown={(e) => d.begin(e, [c.threshold, c.ratio])}
          onPointerMove={(e) => d.move(e, dragTo)}
          onPointerUp={d.end}
          onPointerCancel={d.cancel}
          onDoubleClick={() => d.set({ [c.threshold.id]: c.threshold.default, [c.ratio.id]: c.ratio.default })}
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
      </svg>
      <div className="dv-gr" aria-label="Gain reduction by input level">
        <div className="dv-gr-title">GR</div>
        <GrMeter device={device.id} />
        {GR_LEVELS.map((lvl) => {
          const gr = lvl - out(lvl);
          const text = Math.abs(gr) >= 0.05 ? `${gr > 0 ? "-" : "+"}${Math.abs(gr).toFixed(1)}` : "0.0";
          return (
            <div key={lvl} className="dv-gr-row" title={`At ${lvl} dBFS in: ${text} dB`}>
              <span className="dv-gr-in">{lvl}</span>
              <span className="dv-gr-bar">
                <span style={{ width: `${clamp(Math.abs(gr) / 24, 0, 1) * 100}%` }} />
              </span>
              <span className="dv-gr-val">{text}</span>
            </div>
          );
        })}
        <div className="dv-gr-foot">
          {formatValue(r, c.ratio.unit)} · {formatValue(t, c.threshold.unit)}
        </div>
      </div>
    </div>
  );
}
