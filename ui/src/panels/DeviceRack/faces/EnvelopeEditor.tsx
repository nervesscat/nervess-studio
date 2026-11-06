import { useEffect, useRef, useState } from "react";
import type { ParamInfo } from "../../../api/types";
import { formatValue } from "../../../components";
import { dragHandle, envelopePath, envelopePoints, envelopeWidth, type EnvGeometry, type EnvPoint, type Envelope } from "./envelope";

export interface EnvelopeEditorProps {
  env: Envelope;
  value: (p: ParamInfo) => number;
  /** One gesture's new values (only the params it moved). */
  onCommit: (values: Record<string, number>) => void;
  height?: number;
  seg?: number;
  label?: string;
}

const PAD = 5;
/** Keyboard steps commit once the keys settle, like a knob's. */
const SETTLE_MS = 300;

/**
 * An envelope drawn from its params: drag a handle (Shift fine) or focus it and use the
 * arrows; each gesture is one `set_params`. Double-click a handle to reset its params.
 */
export function EnvelopeEditor({ env, value, onCommit, height = 46, seg = 34, label }: EnvelopeEditorProps) {
  const g: EnvGeometry = { seg, hold: seg * 0.6, height };
  const [local, setLocal] = useState<Record<string, number> | null>(null);
  const drag = useRef<{ i: number; x: number; y: number; start: Record<string, number> } | null>(null);
  const settle = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(settle.current), []);

  const shown = (p: ParamInfo) => local?.[p.id] ?? value(p);
  const pts = envelopePoints(env, shown, g);
  const width = envelopeWidth(env, g);
  const startOf = (pt: EnvPoint) => {
    const out: Record<string, number> = {};
    for (const p of [pt.xParam, pt.yParam]) if (p) out[p.id] = shown(p);
    return out;
  };
  const describe = (pt: EnvPoint) =>
    [pt.xParam, pt.yParam]
      .filter((p): p is ParamInfo => !!p)
      .map((p) => `${p.name} ${formatValue(shown(p), p.unit, p.choices)}`)
      .join(", ");

  const commitLocal = (vals: Record<string, number>) => {
    onCommit(vals);
    // Keep showing them until the studio echoes the change.
    setTimeout(() => setLocal(null), 1200);
  };

  return (
    <svg
      className="fx-env"
      width={width + 2 * PAD}
      height={height + 2 * PAD}
      viewBox={`${-PAD} ${-PAD} ${width + 2 * PAD} ${height + 2 * PAD}`}
      role="group"
      aria-label={label ?? "Envelope"}
    >
      <rect className="fx-env-bg" x={-PAD} y={-PAD} width={width + 2 * PAD} height={height + 2 * PAD} rx={2} />
      <path className="fx-env-fill" d={`${envelopePath(pts)}L${pts[pts.length - 1].x} ${height}L0 ${height}Z`} />
      <path className="fx-env-line" d={envelopePath(pts)} />
      {pts.map((pt, i) =>
        pt.xParam || pt.yParam ? (
          <circle
            key={i}
            className="fx-env-handle"
            cx={pt.x}
            cy={pt.y}
            r={3.5}
            tabIndex={0}
            role="slider"
            aria-label={describe(pt)}
            aria-valuetext={describe(pt)}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              e.preventDefault();
              e.stopPropagation();
              (e.currentTarget as Element).setPointerCapture(e.pointerId);
              drag.current = { i, x: e.clientX, y: e.clientY, start: startOf(pt) };
            }}
            onPointerMove={(e) => {
              const d = drag.current;
              if (!d || d.i !== i) return;
              const k = e.shiftKey ? 0.15 : 1;
              const vals = dragHandle(pt, (p) => d.start[p.id], (e.clientX - d.x) * k, (e.clientY - d.y) * k, g);
              setLocal((l) => ({ ...l, ...vals }));
            }}
            onPointerUp={(e) => {
              const d = drag.current;
              drag.current = null;
              (e.currentTarget as Element).releasePointerCapture?.(e.pointerId);
              if (!d || !local) return;
              const vals: Record<string, number> = {};
              for (const id of Object.keys(d.start)) if (local[id] !== undefined && local[id] !== d.start[id]) vals[id] = local[id];
              if (Object.keys(vals).length) commitLocal(vals);
            }}
            onPointerCancel={() => {
              drag.current = null;
              setLocal(null);
            }}
            onDoubleClick={() => {
              const vals: Record<string, number> = {};
              for (const p of [pt.xParam, pt.yParam]) if (p) vals[p.id] = p.default;
              setLocal((l) => ({ ...l, ...vals }));
              commitLocal(vals);
            }}
            onKeyDown={(e) => {
              const step = e.shiftKey ? 1 : 6;
              const move = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
              if (!move) return;
              e.preventDefault();
              e.stopPropagation();
              const vals = dragHandle(pt, shown, move[0], move[1], g);
              const next = { ...local, ...vals };
              setLocal(next);
              clearTimeout(settle.current);
              const ids = [pt.xParam, pt.yParam].filter((p): p is ParamInfo => !!p).map((p) => p.id);
              settle.current = setTimeout(() => commitLocal(Object.fromEntries(ids.map((id) => [id, next[id]]))), SETTLE_MS);
            }}
          >
            <title>{describe(pt)}</title>
          </circle>
        ) : null,
      )}
    </svg>
  );
}
