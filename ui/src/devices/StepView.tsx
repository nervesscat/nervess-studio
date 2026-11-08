import { useRef } from "react";
import type { ParamInfo } from "../api/types";
import { clamp, formatValue, fromNorm, toNorm } from "../components";
import { stepLayout } from "./steps";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";
import { useWheel } from "./useWheel";

const W = 300;
const H = 96;
const PAD = 8;
const TOP = 10;
const BASE = H - 16;
const GAP = 3;
/** Vertical drag across this many pixels spans a step's whole range. */
const SPAN_PX = 70;

/**
 * A step sequencer as bars: one column per step, its height the level. Drag a column up and
 * down to set it (shift for fine), double-click to reset it, wheel over the view to lift or
 * lower the step under the pointer. Steps past the pattern's length are drawn faint. Each
 * gesture is one `set_params`, so it undoes in one step.
 */
export function StepView({ info, value, setMany }: DeviceViewProps) {
  const l = stepLayout(info.params)!;
  const d = useParamDrag(value, setMany);
  const v = d.shown;
  const n = l.steps.length;
  const len = l.length ? clamp(Math.round(v(l.length)), 1, n) : n;
  const cw = (W - 2 * PAD) / n;
  const hgt = BASE - TOP;
  const yOf = (level: number) => BASE - clamp(level, 0, 1) * hgt;
  /** The step a drag or the wheel is on (kept out of state: it changes on every pointer event). */
  const active = useRef("");
  const hovered = useRef("");
  const wheelRef = useWheel<HTMLDivElement>((dir, fine) => {
    const p = l.steps.find((s) => s.id === hovered.current);
    if (p) d.nudge({ [p.id]: fromNorm(toNorm(v(p), p) + dir * (fine ? 0.01 : 0.05), p) });
  });

  const levelOf = (p: ParamInfo, start: (q: ParamInfo) => number, dy: number, fine: boolean) => {
    const range = p.max - p.min;
    const delta = (-dy / SPAN_PX) * range * (fine ? 0.15 : 1);
    return { [p.id]: clamp(start(p) + delta, p.min, p.max) };
  };

  const pattern = `${len} of ${n} steps`;
  return (
    <div className="dv-steps" ref={wheelRef} onPointerLeave={() => (hovered.current = "")}>
      <svg
        className="dv-graph dv-step-grid"
        width={W}
        height={H}
        viewBox={`0 0 ${W} ${H}`}
        role="group"
        aria-label={`${info.name} steps: ${pattern}`}
        onPointerMove={(e) => {
          const p = l.steps.find((s) => s.id === active.current);
          if (p) d.move(e, (start, _dx, dy, fine) => levelOf(p, start, dy, fine));
        }}
        onPointerUp={(e) => {
          active.current = "";
          d.end(e);
        }}
        onPointerCancel={() => {
          active.current = "";
          d.cancel();
        }}
      >
        <rect className="dv-bg" width={W} height={H} rx={2} />
        <line className="dv-grid is-zero" x1={PAD} x2={W - PAD} y1={BASE} y2={BASE} />
        {l.steps.map((p, i) => {
          const level = v(p);
          const x = PAD + i * cw;
          const on = i < len;
          return (
            <g
              key={p.id}
              className={`dv-step${on ? "" : " is-past"}`}
              onPointerEnter={() => (hovered.current = p.id)}
              onPointerDown={(e) => {
                if (!d.begin(e, [p])) return;
                active.current = p.id;
              }}
              onDoubleClick={() => d.set({ [p.id]: p.default })}
            >
              <rect className="dv-step-hit" x={x} y={TOP} width={cw} height={hgt + 6} />
              <rect className="dv-step-bar" x={x + GAP / 2} y={yOf(toNorm(level, p))} width={Math.max(cw - GAP, 1)} height={Math.max(BASE - yOf(toNorm(level, p)), 1)} rx={1}>
                <title>{`Step ${i + 1}: ${formatValue(level, p.unit)}`}</title>
              </rect>
              {i % 4 === 0 && (
                <text className="dv-axis" x={x + GAP / 2} y={H - 3}>
                  {i + 1}
                </text>
              )}
            </g>
          );
        })}
      </svg>
    </div>
  );
}
