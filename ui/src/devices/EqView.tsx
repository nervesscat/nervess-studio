import { useState } from "react";
import type { ParamInfo } from "../api/types";
import { clamp, formatValue } from "../components";
import { cascadeDb, FREQ_GRID, freqLabel, freqToX, linePath, logFreqs, xToFreq } from "./curves";
import { bandSections, bandType, eqLayout, hasGain, type EqBand } from "./layouts";
import type { DeviceViewProps } from "./types";
import { useParamDrag } from "./useParamDrag";
import { useWheel } from "./useWheel";

const W = 300;
const H = 112;
const RANGE_DB = 18;
const FREQS = logFreqs(160);

const fx = (hz: number) => freqToX(hz) * W;
/** What goes past the graph runs along its edge. */
const dbY = (db: number) => clamp(H / 2 - (db / RANGE_DB) * (H / 2 - 6), 0, H);

/**
 * A parametric EQ's curve with a handle per band: drag sideways for frequency, up and down for
 * gain (Shift fine), the wheel for Q; double-click resets a band. Cuts drag frequency only and
 * toggle on double-click, and so do bands with a switch. A drag turns on a band that is off: it
 * would change nothing otherwise. Each gesture is one `set_params`.
 */
export function EqView({ info, value, setMany }: DeviceViewProps) {
  const eq = eqLayout(info.params)!;
  const d = useParamDrag(value, setMany);
  const [hover, setHover] = useState<string | null>(null);
  const v = d.shown;
  const sections = eq.bands.map((b) => bandSections(b, v, eq.bands.filter((x) => x.kind === "band").indexOf(b), eq.scale ? v(eq.scale) : 1));
  const total = cascadeDb(sections.flat(), FREQS);
  const totalPath = linePath(FREQS.map((f, i) => [fx(f), dbY(total[i])]));
  const focused = hover ? eq.bands.find((b) => b.key === hover) : undefined;

  const handleY = (b: EqBand) => clamp(dbY(hasGain(b, v) ? v(b.gain!) : 0), 6, H - 6);
  const describe = (b: EqBand) =>
    [bandType(b, v), ...[b.freq, hasGain(b, v) ? b.gain : undefined, usesSlope(b) ? b.slope : b.q]
      .filter((p): p is ParamInfo => !!p)
      .map((p) => `${p.name} ${formatValue(v(p), p.unit, p.choices)}`), enabled(b) ? null : "off"]
      .filter(Boolean)
      .join(", ");
  /** What the handle stands for: "Band 1", "Low cut". */
  const title = (b: EqBand) => (b.kind === "band" ? `Band ${b.label}` : b.kind === "lowcut" ? "Low cut" : "High cut");
  /** Compact values for the corner readout: "1.20 kHz  +4.5 dB  Q 1.40". */
  const readout = (b: EqBand) =>
    enabled(b)
      ? [
          bandType(b, v),
          formatValue(v(b.freq), b.freq.unit),
          hasGain(b, v) && formatValue(v(b.gain!), b.gain!.unit),
          b.q && !usesSlope(b) && `Q ${v(b.q).toFixed(2)}`,
          usesSlope(b) && b.slope!.choices[Math.round(v(b.slope!))],
        ]
          .filter(Boolean)
          .join("  ")
      : "off";
  const enabled = (b: EqBand) => !b.on || v(b.on) >= 0.5;
  const usesSlope = (b: EqBand) => !!b.slope && (b.kind !== "band" || /cut/i.test(bandType(b, v) ?? ""));

  const dragTo = (b: EqBand) => (start: (p: ParamInfo) => number, dx: number, dy: number, fine: boolean) => {
    const k = fine ? 0.15 : 1;
    const out: Record<string, number> = {};
    out[b.freq.id] = clamp(xToFreq(freqToX(start(b.freq)) + (dx * k) / W), b.freq.min, b.freq.max);
    if (hasGain(b, v)) out[b.gain!.id] = clamp(start(b.gain!) - (dy * k * RANGE_DB) / (H / 2 - 6), b.gain!.min, b.gain!.max);
    // Past a shaky press only: a double-click switches the band itself.
    if (b.on && Math.hypot(dx, dy) > 3) out[b.on.id] = 1;
    return out;
  };

  /** Q up (narrower) or down by a step; Shift for a fine one. */
  const qStep = (b: EqBand, dir: number, fine: boolean): Record<string, number> =>
    b.q ? { [b.q.id]: clamp(v(b.q) * Math.pow(fine ? 1.03 : 1.12, dir), b.q.min, b.q.max) } : {};
  // The wheel over a band's handle sets its Q (and keeps the rack from scrolling).
  const wheelRef = useWheel<SVGSVGElement>((dir, fine) => {
    if (focused?.q) d.nudge(qStep(focused, dir, fine));
  }, () => !!focused?.q);

  return (
    <svg ref={wheelRef} className="dv-graph dv-eq" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="group" aria-label={`${info.name} curve`}>
      <rect className="dv-bg" width={W} height={H} rx={2} />
      {FREQ_GRID.map((f) => (
        <g key={f}>
          <line className={`dv-grid${f === 100 || f === 1000 || f === 10_000 ? " is-major" : ""}`} x1={fx(f)} x2={fx(f)} y1={0} y2={H} />
          <text className="dv-axis" x={fx(f) + 2} y={H - 3}>{freqLabel(f)}</text>
        </g>
      ))}
      {[-12, -6, 6, 12].map((db) => (
        <g key={db}>
          <line className="dv-grid" x1={0} x2={W} y1={dbY(db)} y2={dbY(db)} />
          <text className="dv-axis" x={2} y={dbY(db) - 2}>{db > 0 ? `+${db}` : db}</text>
        </g>
      ))}
      <line className="dv-grid is-zero" x1={0} x2={W} y1={dbY(0)} y2={dbY(0)} />
      {focused && enabled(focused) && (
        <path
          className="dv-band-curve"
          d={linePath(cascadeDb(sections[eq.bands.indexOf(focused)], FREQS).map((db, i) => [fx(FREQS[i]), dbY(db)]))}
        />
      )}
      <path className="dv-fill" d={`${totalPath}L${W} ${dbY(0)}L0 ${dbY(0)}Z`} />
      <path className="dv-curve" d={totalPath} />
      {eq.bands.map((b) => (
        <g
          key={b.key}
          className={`dv-handle${enabled(b) ? "" : " is-off"}${b.kind === "band" ? "" : " is-cut"}`}
          transform={`translate(${fx(v(b.freq)).toFixed(1)} ${handleY(b).toFixed(1)})`}
          tabIndex={0}
          role="slider"
          aria-label={`${title(b)}: ${describe(b)}`}
          aria-valuetext={describe(b)}
          onPointerEnter={() => setHover(b.key)}
          onPointerLeave={() => !d.dragging() && setHover(null)}
          onFocus={() => setHover(b.key)}
          onBlur={() => setHover(null)}
          onPointerDown={(e) => d.begin(e, [b.freq, b.gain, b.on].filter((p): p is ParamInfo => !!p))}
          onPointerMove={(e) => d.move(e, dragTo(b))}
          onPointerUp={d.end}
          onPointerCancel={d.cancel}
          onDoubleClick={() => {
            if (b.on) d.set({ [b.on.id]: enabled(b) ? 0 : 1 });
            else d.set(Object.fromEntries([b.freq, b.gain, b.q].filter((p): p is ParamInfo => !!p).map((p) => [p.id, p.default])));
          }}
          onKeyDown={(e) => {
            if (b.q && (e.key === "PageUp" || e.key === "PageDown")) {
              e.preventDefault();
              e.stopPropagation();
              d.nudge(qStep(b, e.key === "PageUp" ? 1 : -1, e.shiftKey));
              return;
            }
            // The band, not the device it is in: off, or flat where it has no switch.
            if (e.key === "Delete" || e.key === "Backspace") {
              e.preventDefault();
              e.stopPropagation();
              if (b.on) enabled(b) && d.set({ [b.on.id]: 0 });
              else if (b.gain) d.set({ [b.gain.id]: b.gain.default });
              else d.set({ [b.freq.id]: b.freq.default });
              return;
            }
            const step = e.shiftKey ? 1 : 6;
            const mv = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
            if (!mv) return;
            e.preventDefault();
            e.stopPropagation();
            d.nudge({ ...dragTo(b)(v, mv[0], mv[1], false), ...(b.on && { [b.on.id]: 1 }) });
          }}
        >
          <circle r={5.5} />
          <text y={3}>{b.label}</text>
          <title>{describe(b)}</title>
        </g>
      ))}
      {focused && (
        <text className="dv-readout" x={W - 4} y={10}>
          {`${title(focused)}  ${readout(focused)}`}
        </text>
      )}
    </svg>
  );
}
