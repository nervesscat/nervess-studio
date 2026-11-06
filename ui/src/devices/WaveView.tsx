import { useMemo } from "react";
import { clamp } from "../components";
import { linePath } from "./curves";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";
import { useWheel } from "./useWheel";
import { TABLE_SHAPES, WAVES, frame, frameIndex, waveAt, waveLayout } from "./wavetables";

const W = 300;
const H = 96;
/** Waves drawn in the stack, first to last. */
const STACK = 12;
const STACK_PTS = 48;
const SW = 92;
const SAMP = 11;
const DX = 4.4;
const DY = 5.6;
/** Where wave `depth` (0 = first, STACK - 1 = last) sits in the stack. */
const origin = (depth: number) => [4 + depth * DX, H - 16 - depth * DY] as const;
const stackPath = (wave: readonly number[], depth: number) => {
  const [ox, oy] = origin(depth);
  return linePath(wave.map((y, i) => [ox + (i / (wave.length - 1)) * SW, oy - y * SAMP]));
};
const BIG_X = 158;
const BIG_W = W - BIG_X - 6;
const BIG_MID = H / 2;
const BIG_AMP = H / 2 - 10;

/**
 * A wavetable as a stack of its waves, the one at the current Position lit, beside that wave
 * drawn large. Drag (either way), scroll or use the arrows to move Position; double-click
 * resets it. Each gesture is one `set_params`.
 */
export function WaveView({ info, value, setMany }: DeviceViewProps) {
  const l = waveLayout(info.params)!;
  const d = useParamDrag(value, setMany);
  const v = d.shown;
  const tableName = l.table.choices[Math.round(v(l.table))] ?? l.table.choices[0];
  const shape = TABLE_SHAPES[tableName];
  const pos = clamp(v(l.position), 0, 1);
  const interp = !!l.interpolate && v(l.interpolate) >= 0.5;

  const stack = useMemo(
    () => Array.from({ length: STACK }, (_, i) => frame(shape, Math.round((i * (WAVES - 1)) / (STACK - 1)), STACK_PTS)),
    [shape],
  );
  const shownPos = interp ? pos : frameIndex(pos) / (WAVES - 1);
  const depth = shownPos * (STACK - 1);
  const small = waveAt(shape, pos, interp, STACK_PTS);
  const big = waveAt(shape, pos, interp, 160);
  const bigPath = linePath(big.map((y, i) => [BIG_X + (i / (big.length - 1)) * BIG_W, BIG_MID - y * BIG_AMP]));
  const describe = `${tableName}, position ${pos.toFixed(2)} (wave ${frameIndex(pos) + 1} of ${WAVES})`;

  const to = (p: number) => ({ [l.position.id]: clamp(p, l.position.min, l.position.max) });
  const ref = useWheel<SVGSVGElement>((dir, fine) => d.nudge(to(v(l.position) + dir * (fine ? 1 / (WAVES - 1) : 0.04))));

  return (
    <svg
      ref={ref}
      className="dv-graph dv-wave"
      width={W}
      height={H}
      viewBox={`0 0 ${W} ${H}`}
      tabIndex={0}
      role="slider"
      aria-label={`${info.name} ${l.position.name}`}
      aria-valuemin={l.position.min}
      aria-valuemax={l.position.max}
      aria-valuenow={pos}
      aria-valuetext={describe}
      onPointerDown={(e) => d.begin(e, [l.position])}
      onPointerMove={(e) => d.move(e, (start, dx, dy, fine) => to(start(l.position) + ((dx - dy) / 160) * (fine ? 0.15 : 1)))}
      onPointerUp={d.end}
      onPointerCancel={d.cancel}
      onDoubleClick={() => d.set({ [l.position.id]: l.position.default })}
      onKeyDown={(e) => {
        const dir = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
        if (!dir) return;
        e.preventDefault();
        e.stopPropagation();
        d.nudge(to(v(l.position) + dir * (e.shiftKey ? 1 / (WAVES - 1) : 0.04)));
      }}
    >
      <title>{describe}</title>
      <rect className="dv-bg" width={W} height={H} rx={2} />
      {/* Back to front, each wave hiding the ones behind it. */}
      {stack
        .map((w, i) => ({ w, i }))
        .reverse()
        .map(({ w, i }) => {
          const [ox, oy] = origin(i);
          const p = stackPath(w, i);
          return (
            <g key={i}>
              <path className="dv-wave-hide" d={`${p}L${ox + SW} ${oy + SAMP + 2}L${ox} ${oy + SAMP + 2}Z`} />
              <path className="dv-wave-frame" d={p} />
            </g>
          );
        })}
      <path className="dv-curve dv-wave-now" d={stackPath(small, depth)} />
      <text className="dv-axis" x={4} y={H - 3}>1</text>
      <text className="dv-axis" x={origin(STACK - 1)[0] + SW} y={8} textAnchor="end">{WAVES}</text>
      <line className="dv-grid" x1={BIG_X - 4} x2={BIG_X - 4} y1={4} y2={H - 4} />
      <line className="dv-grid is-zero" x1={BIG_X} x2={BIG_X + BIG_W} y1={BIG_MID} y2={BIG_MID} />
      <path className="dv-fill" d={`${bigPath}L${BIG_X + BIG_W} ${BIG_MID}L${BIG_X} ${BIG_MID}Z`} />
      <path className="dv-curve" d={bigPath} />
      <text className="dv-axis" x={BIG_X} y={9}>{tableName}</text>
      <text className="dv-axis" x={BIG_X + BIG_W} y={H - 3} textAnchor="end">
        {pos.toFixed(2)} · {frameIndex(pos) + 1}/{WAVES}
      </text>
    </svg>
  );
}
