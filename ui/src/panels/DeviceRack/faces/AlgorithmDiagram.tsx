import type { Algorithm } from "./algorithm";
import { layoutAlgorithm } from "./algorithm";

export interface AlgorithmDiagramProps {
  algorithm: Algorithm;
  /** Operator levels 0..1 (box fill), by operator number. */
  levels?: Record<number, number>;
  /** Draws a feedback loop on this operator. */
  feedbackOp?: number;
  feedback?: number;
  selected?: number | null;
  onSelect?: (op: number) => void;
}

const BOX = 20;
const GAP_X = 10;
const GAP_Y = 14;
const PAD = 8;

/** Operators as boxes, modulators above what they modulate, carriers on the output line. */
export function AlgorithmDiagram({ algorithm, levels = {}, feedbackOp, feedback = 0, selected, onSelect }: AlgorithmDiagramProps) {
  const lay = layoutAlgorithm(algorithm);
  const w = lay.cols * BOX + (lay.cols - 1) * GAP_X + 2 * PAD + 8;
  const h = lay.rows * BOX + (lay.rows - 1) * GAP_Y + 2 * PAD + 12;
  const pos = new Map(lay.ops.map((o) => [o.op, { x: PAD + o.col * (BOX + GAP_X), y: PAD + (lay.rows - 1 - o.row) * (BOX + GAP_Y) }]));
  const outY = h - PAD - 2;
  const carrierPos = lay.ops.filter((o) => o.carrier).map((o) => ({ x: pos.get(o.op)!.x + BOX / 2, bottom: pos.get(o.op)!.y + BOX }));
  const carriers = carrierPos.map((c) => c.x);
  return (
    <svg className="fx-algo" width={w} height={h} role="img" aria-label={`Algorithm: ${describeAlgorithm(algorithm)}`}>
      {algorithm.edges.map(([from, to], i) => {
        const a = pos.get(from)!;
        const b = pos.get(to)!;
        return <path key={i} className="fx-algo-edge" d={`M${a.x + BOX / 2} ${a.y + BOX}L${b.x + BOX / 2} ${b.y}`} />;
      })}
      {carriers.length > 0 && (
        <>
          {carrierPos.map((c, i) => (
            <path key={i} className="fx-algo-out" d={`M${c.x} ${c.bottom}V${outY}`} />
          ))}
          <path className="fx-algo-out" d={`M${Math.min(...carriers)} ${outY}H${Math.max(...carriers) + 6}`} />
          <path className="fx-algo-out" d={`M${Math.max(...carriers) + 6} ${outY - 3}l4 3l-4 3z`} />
        </>
      )}
      {feedbackOp !== undefined && pos.has(feedbackOp) && (() => {
        const p = pos.get(feedbackOp)!;
        const x = p.x + BOX;
        return (
          <path
            className={`fx-algo-fb${feedback > 0 ? " is-on" : ""}`}
            d={`M${x} ${p.y + BOX / 2 + 3}h4V${p.y - 4}H${p.x + BOX / 2}V${p.y}`}
          >
            <title>Feedback on operator {feedbackOp}</title>
          </path>
        );
      })()}
      {lay.ops.map((o) => {
        const p = pos.get(o.op)!;
        const lvl = Math.max(0, Math.min(1, levels[o.op] ?? 1));
        return (
          <g
            key={o.op}
            className={`fx-algo-op${o.carrier ? " is-carrier" : ""}${selected === o.op ? " is-selected" : ""}`}
            transform={`translate(${p.x} ${p.y})`}
            onClick={() => onSelect?.(o.op)}
          >
            <rect width={BOX} height={BOX} rx={2} />
            <rect className="fx-algo-level" y={BOX * (1 - lvl)} width={BOX} height={BOX * lvl} rx={2} />
            <text x={BOX / 2} y={BOX / 2 + 4} textAnchor="middle">
              {o.op}
            </text>
            <title>{`Operator ${o.op}${o.carrier ? " (carrier)" : " (modulator)"}`}</title>
          </g>
        );
      })}
    </svg>
  );
}

/** "4 → 3 → 2 → 1; carriers 1" in words for screen readers and titles. */
export function describeAlgorithm(a: Algorithm): string {
  const mods = a.edges.map(([f, t]) => `${f}→${t}`).join(", ");
  return `${mods || "no modulation"}; carriers ${a.carriers.join(", ")}`;
}
