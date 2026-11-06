import type { ParamInfo } from "../api/types";
import { clamp, formatValue, fromNorm, toNorm } from "../components";
import { ARP_INTERVALS, arpLayout, arpSteps, stepMs } from "./arps";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";
import { useWheel } from "./useWheel";

const W = 300;
const H = 96;
const COLS = 16;
/** Semitone rows, top to bottom: an octave above the note down to the note. */
const ROWS = Array.from({ length: 13 }, (_, i) => 12 - i);
const LEFT = 16;
const TOP = 10;
const CW = (W - LEFT) / COLS;
const RH = (H - TOP) / ROWS.length;
const rowY = (semi: number) => TOP + (12 - semi) * RH;

/**
 * A tracker arpeggio as a step grid: a column per step (the pattern cycled across 16), a row
 * per semitone above the note, each step's interval lit. Chord chips pick the pattern; the
 * rate drags up and down (wheel over the view, arrows on the rate). Each change is one
 * `set_params`.
 */
export function ArpView({ info, value, setMany }: DeviceViewProps) {
  const a = arpLayout(info.params)!;
  const d = useParamDrag(value, setMany);
  const v = d.shown;
  const idx = Math.round(v(a.arp));
  const label = a.arp.choices[idx] ?? "";
  const steps = arpSteps(label, COLS);
  const off = label === "Off";
  const hz = a.rate ? v(a.rate) : 20;
  const ms = stepMs(hz);
  const used = new Set(steps ?? []);
  const len = ARP_INTERVALS[label]?.length || 1;

  const rateBy = (rate: ParamInfo, start: number, delta: number) => ({ [rate.id]: clamp(fromNorm(toNorm(start, rate) + delta, rate), rate.min, rate.max) });
  const wheelRef = useWheel<HTMLDivElement>((dir, fine) => {
    if (a.rate) d.nudge(rateBy(a.rate, v(a.rate), dir * (fine ? 0.005 : 0.03)));
  });
  const rateText = a.rate ? `${formatValue(hz, a.rate.unit)} · ${ms.toFixed(ms < 10 ? 1 : 0)} ms/step` : "";

  return (
    <div className="dv-arp" ref={wheelRef}>
      <svg className="dv-graph dv-arp-grid" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`${a.arp.name}: ${label}${steps && !off ? ` (${ARP_INTERVALS[label].join(" ")})` : ""}`}>
        <rect className="dv-bg" width={W} height={H} rx={2} />
        {ROWS.map((semi) => (
          <g key={semi}>
            <rect className={`dv-arp-row${semi % 12 === 0 ? " is-root" : ""}`} x={LEFT} y={rowY(semi)} width={W - LEFT} height={RH} />
            {(semi % 12 === 0 || used.has(semi)) && (
              <text className={`dv-axis${used.has(semi) ? " is-used" : ""}`} x={LEFT - 3} y={rowY(semi) + RH - 1} textAnchor="end">
                {semi}
              </text>
            )}
          </g>
        ))}
        {Array.from({ length: COLS + 1 }, (_, c) => (
          <line key={c} className={`dv-grid${c % 4 === 0 ? " is-major" : ""}`} x1={LEFT + c * CW} x2={LEFT + c * CW} y1={TOP} y2={H} />
        ))}
        {[0, 4, 8, 12].map((c) => (
          <text key={c} className="dv-axis" x={LEFT + c * CW + 2} y={TOP - 2}>
            {Math.round(c * ms)}
          </text>
        ))}
        <text className="dv-axis" x={W - 2} y={TOP - 2} textAnchor="end">ms</text>
        {steps?.map((semi, c) => (
          <rect key={c} className={`dv-arp-cell${off ? " is-off" : ""}${c % len === 0 ? " is-start" : ""}`} x={LEFT + c * CW + 1} y={rowY(semi) + 0.5} width={CW - 2} height={RH - 1} rx={1} />
        ))}
      </svg>
      <div className="dv-arp-bar">
        <div className="dv-arp-chords" role="radiogroup" aria-label={a.arp.name}>
          {a.arp.choices.map((c, i) => (
            <button key={c} type="button" role="radio" aria-checked={i === idx} className={`dv-chip${i === idx ? " is-on" : ""}`} onClick={() => i !== idx && d.set({ [a.arp.id]: i })}>
              {c}
            </button>
          ))}
        </div>
        {a.rate && (
          <span
            className="dv-arp-rate"
            tabIndex={0}
            role="slider"
            aria-label={a.rate.name}
            aria-valuemin={a.rate.min}
            aria-valuemax={a.rate.max}
            aria-valuenow={hz}
            aria-valuetext={rateText}
            title={`${a.rate.name}: drag up and down`}
            onPointerDown={(e) => d.begin(e, [a.rate!])}
            onPointerMove={(e) => d.move(e, (start, _dx, dy, fine) => rateBy(a.rate!, start(a.rate!), (-dy / 120) * (fine ? 0.15 : 1)))}
            onPointerUp={d.end}
            onPointerCancel={d.cancel}
            onDoubleClick={() => d.set({ [a.rate!.id]: a.rate!.default })}
            onKeyDown={(e) => {
              const dir = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
              if (!dir) return;
              e.preventDefault();
              e.stopPropagation();
              d.nudge(rateBy(a.rate!, v(a.rate!), dir * (e.shiftKey ? 0.005 : 0.03)));
            }}
          >
            {rateText}
          </span>
        )}
      </div>
    </div>
  );
}
