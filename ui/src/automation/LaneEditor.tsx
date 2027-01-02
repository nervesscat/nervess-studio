import { useEffect, useRef, useState } from "react";
import type { AutomationLane, AutomationPoint, Beats, Command } from "../api/types";
import { onFrame } from "../components";
import { askPointValue } from "./askValue";
import { STRIP_HINT } from "./hint";
import { currentBeat, useStudio } from "../store";
import { snapTo } from "../lib/time";
import { addPoint, copyRange, curveFromDrag, movePoint, pastePoints, removePoint, removeRange, secondPress, segmentAt, setCurve, setShape, SEGMENT_SHAPES, valueAt, type LaneTarget } from "./model";

/** Points copied from any lane, beats relative to the copied range's start. */
let clipboard: AutomationPoint[] = [];
export const automationClipboard = () => clipboard;

const PAD = 5;

export interface LaneEditorProps {
  lane: AutomationLane | null;
  target: LaneTarget;
  width: number;
  height: number;
  pxPerBeat: number;
  /** Scroll in px from beat 0. */
  scrollX: number;
  /** The snap step for a gesture (0: off); Alt asks for free placement. */
  step: (alt: boolean) => number;
  /** How a beat goes to that step (default: counted from the song's start). */
  snap?: (beat: number, step: number) => number;
  run: (...c: Command[]) => unknown;
  /** Told when the selected range changes (null: none). */
  onRange?: (range: { from: Beats; to: Beats } | null) => void;
}

type Drag =
  | { kind: "point"; index: number; beat: Beats; value: number; moved: boolean; x0: number; y0: number; /** A new one (after the last): added when it is let go. */ added?: { beat: Beats } }
  | { kind: "curve"; index: number; y0: number; start: number; curve: number; moved: boolean }
  | { kind: "range"; from: Beats; to: Beats };

/**
 * One automation lane in arrangement time. Click adds a breakpoint (snapped; Alt free), which
 * follows the pointer until it is let go; drag
 * moves one (Shift keeps its beat), double-click or Enter types its value, right-click removes it, Ctrl-drag between
 * two points bends the curve (Ctrl-click straightens it), right-click between two points picks
 * the segment's shape (linear, exponential, S-curve, step, Bezier; S cycles it under the
 * pointer), Shift-drag selects a range that Delete clears and Ctrl+C / Ctrl+X / Ctrl+V copy,
 * cut and paste. Each gesture is one command.
 */
export function LaneEditor({ lane, target, width, height, pxPerBeat, scrollX, step, snap: toGrid = snapTo, run, onRange }: LaneEditorProps) {
  const svg = useRef<SVGSVGElement>(null);
  const head = useRef<SVGLineElement>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [range, setRange] = useState<{ from: Beats; to: Beats } | null>(null);
  const [hover, setHover] = useState<Beats | null>(null);
  const onRangeRef = useRef(onRange);
  onRangeRef.current = onRange;
  useEffect(() => onRangeRef.current?.(range), [range]);
  // The shape menu for the segment after point `index`, at (x, y).
  const [menu, setMenu] = useState<{ x: number; y: number; index: number } | null>(null);

  const h = height;
  const yOf = (v: number) => PAD + (1 - target.toNorm(v)) * (h - 2 * PAD);
  const vOf = (y: number) => target.fromNorm(1 - (Math.max(PAD, Math.min(h - PAD, y)) - PAD) / (h - 2 * PAD));
  const xOf = (b: Beats) => b * pxPerBeat - scrollX;
  const bOf = (x: number) => (x + scrollX) / pxPerBeat;
  const at = (e: { clientX: number; clientY: number }) => {
    const r = svg.current!.getBoundingClientRect();
    return [e.clientX - r.left, e.clientY - r.top] as const;
  };
  const snap = (b: Beats, alt: boolean) => {
    const s = step(alt);
    return Math.max(0, s > 0 ? toGrid(b, s) : b);
  };

  // The playhead, moved every frame without a render.
  useEffect(
    () =>
      onFrame(() => {
        const el = head.current;
        if (!el) return;
        const x = currentBeat() * pxPerBeat - scrollX;
        el.setAttribute("transform", `translate(${Math.round(x)},0)`);
        el.style.visibility = x < 0 || x > width ? "hidden" : "visible";
        return useStudio.getState().transport.playing ? undefined : false;
      }, svg.current),
    [pxPerBeat, scrollX, width],
  );

  // Points as drawn, with a drag applied.
  const fresh = drag?.kind === "point" && drag.added ? [{ beat: drag.beat, value: drag.value }] : [];
  const points: AutomationPoint[] = [...(lane?.points ?? []), ...fresh].map((p, i) => {
    if (drag?.kind === "point" && drag.index === i) return { ...p, beat: drag.beat, value: drag.value };
    if (drag?.kind === "curve" && drag.index === i) return { ...p, curve: drag.curve };
    return p;
  });
  const order = points.map((p, i) => ({ p, i })).sort((a, b) => a.p.beat - b.p.beat);
  const drawn = order.map((o) => o.p);
  const from = Math.max(0, bOf(0));
  const to = bOf(width);
  const steps = Math.max(2, Math.min(600, Math.ceil(width / 3)));
  // Sampled across the view, plus each point's beat (and just before it) so steps stay square.
  const beats =
    to > from
      ? [
          ...Array.from({ length: steps + 1 }, (_, i) => from + ((to - from) * i) / steps),
          ...drawn.flatMap((p) => (p.beat > from && p.beat < to ? [p.beat - 1e-6, p.beat] : [])),
        ].sort((a, b) => a - b)
      : [];
  const line = beats.map((b) => `${xOf(b).toFixed(1)},${yOf(valueAt(drawn, b, target.current)).toFixed(1)}`).join(" ");

  const commit = (c: Command | null) => {
    if (c) void run(c);
  };
  const shownRange = drag?.kind === "range" ? drag : range;

  /** Types the value of a point. */
  const typeValue = async (index: number) => {
    const p = lane?.points[index];
    if (!lane || !p) return;
    const value = await askPointValue(target, p.value, p.beat);
    if (value !== null) commit(movePoint(lane, index, { beat: p.beat, value, curve: p.curve ?? 0 }));
  };
  // The point the last press was on, and whether the one before it was on it too: the second
  // click of a double click that has just made a point does not ask for its value.
  const pressed = useRef<{ index: number; twice: boolean } | null>(null);

  const lastAdd = useRef<{ x: number; y: number; at: number } | null>(null);

  const onDown = (e: React.PointerEvent<SVGSVGElement>) => {
    if (e.button !== 0) return;
    pressed.current = null;
    if (menu) return setMenu(null);
    svg.current?.focus();
    const [x, y] = at(e);
    const beat = bOf(x);
    e.currentTarget.setPointerCapture(e.pointerId);
    if (e.shiftKey) {
      const b = snap(beat, e.altKey);
      setDrag({ kind: "range", from: b, to: b });
      return;
    }
    setRange(null);
    if ((e.ctrlKey || e.metaKey) && lane) {
      const i = segmentAt(lane.points, beat);
      if (i >= 0) setDrag({ kind: "curve", index: i, y0: y, start: lane.points[i].curve ?? 0, curve: lane.points[i].curve ?? 0, moved: false });
      return;
    }
    if (secondPress(lastAdd, x, y)) return;
    const b = snap(beat, e.altKey);
    setDrag({ kind: "point", index: lane?.points.length ?? 0, beat: b, value: vOf(y), moved: false, x0: x, y0: y, added: { beat: b } });
  };

  const onPointDown = (e: React.PointerEvent, index: number) => {
    e.stopPropagation();
    if (!lane) return;
    if (e.button === 2) return commit(removePoint(lane, index));
    if (e.button !== 0) return;
    svg.current?.focus();
    const [x, y] = at(e);
    svg.current?.setPointerCapture(e.pointerId);
    const p = lane.points[index];
    pressed.current = { index, twice: pressed.current?.index === index };
    setDrag({ kind: "point", index, beat: p.beat, value: p.value, moved: false, x0: x, y0: y });
  };

  const onMove = (e: React.PointerEvent) => {
    const [x, y] = at(e);
    setHover(bOf(x));
    if (drag?.kind === "range") return setDrag({ ...drag, to: snap(bOf(x), e.altKey) });
    if (!drag) return;
    if (drag.kind === "point") {
      if (!drag.moved && Math.hypot(x - drag.x0, y - drag.y0) < 3) return;
      const p = drag.added ?? lane?.points[drag.index];
      if (!p) return;
      setDrag({ ...drag, beat: e.shiftKey ? p.beat : snap(bOf(x), e.altKey), value: vOf(y), moved: true });
    } else if (drag.kind === "curve" && lane) {
      const a = lane.points[drag.index];
      const b = lane.points[drag.index + 1];
      const rising = target.toNorm(b.value) > target.toNorm(a.value);
      setDrag({ ...drag, curve: curveFromDrag(drag.start, y - drag.y0, rising), moved: true });
    }
  };

  const onUp = () => {
    if (drag?.kind === "point" && drag.added) commit(addPoint(lane, target.target, { beat: drag.beat, value: drag.value }));
    else if (drag && lane) {
      if (drag.kind === "point" && drag.moved) {
        commit(movePoint(lane, drag.index, { beat: drag.beat, value: drag.value, curve: lane.points[drag.index]?.curve ?? 0 }));
      } else if (drag.kind === "curve") {
        commit(setCurve(lane, drag.index, drag.moved ? drag.curve : 0));
      }
    }
    if (drag?.kind === "range") setRange(Math.abs(drag.to - drag.from) > 1e-9 ? { from: Math.min(drag.from, drag.to), to: Math.max(drag.from, drag.to) } : null);
    setDrag(null);
  };

  const onKey = (e: React.KeyboardEvent) => {
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (range && (e.key === "Delete" || e.key === "Backspace")) {
      if (lane) commit(removeRange(lane, range.from, range.to));
    } else if (mod && (k === "c" || k === "x") && range) {
      clipboard = copyRange(lane, range.from, range.to);
      if (k === "x" && lane) commit(removeRange(lane, range.from, range.to));
    } else if (mod && k === "v") {
      const where = range?.from ?? snap(hover ?? currentBeat(), false);
      commit(pastePoints(lane, target.target, clipboard, where));
    } else if (e.key === "Escape" && (range || menu)) {
      setRange(null);
      setMenu(null);
    } else if (k === "s" && !mod && lane && hover != null && segmentAt(lane.points, hover) >= 0) {
      const i = segmentAt(lane.points, hover);
      const now = SEGMENT_SHAPES.findIndex((s) => s.shape === (lane.points[i].shape ?? "linear"));
      commit(setShape(lane, i, SEGMENT_SHAPES[(now + (e.shiftKey ? SEGMENT_SHAPES.length - 1 : 1)) % SEGMENT_SHAPES.length].shape));
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const onPointKey = (e: React.KeyboardEvent, index: number) => {
    if (!lane) return;
    const p = lane.points[index];
    const coarse = e.shiftKey ? 0.1 : 0.02;
    let next: { beat: Beats; value: number } | null = null;
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      const n = Math.max(0, Math.min(1, target.toNorm(p.value) + (e.key === "ArrowUp" ? coarse : -coarse)));
      next = { beat: p.beat, value: target.fromNorm(n) };
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      const d = (step(false) || 0.25) * (e.key === "ArrowRight" ? 1 : -1);
      next = { beat: Math.max(0, p.beat + d), value: p.value };
    } else if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      return void typeValue(index);
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      e.stopPropagation();
      return commit(removePoint(lane, index));
    } else return;
    e.preventDefault();
    e.stopPropagation();
    commit(movePoint(lane, index, { ...next, curve: p.curve ?? 0 }));
  };

  const readout = drag?.kind === "point" ? { x: xOf(drag.beat), y: yOf(drag.value), text: target.format(drag.value) } : null;
  const fmtBeat = (b: Beats) => +(b + 1).toFixed(3);
  return (
    <svg
      ref={svg}
      className={`auto-lane${lane && !lane.enabled ? " is-off" : ""}`}
      width={width}
      height={h}
      tabIndex={0}
      role="group"
      aria-label={`Automation of ${target.label}`}
      data-hint={STRIP_HINT}
      data-testid="automation-editor"
      data-target={target.key}
      data-px-per-beat={pxPerBeat}
      data-scroll-x={scrollX}
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={() => {
        setDrag(null);
        lastAdd.current = null; // nothing was added: a press at the same place is a new one
      }}
      // On the lane itself: a pressed point hands the pointer to it.
      onDoubleClick={() => pressed.current?.twice && void typeValue(pressed.current.index)}
      onPointerLeave={() => setHover(null)}
      onKeyDown={onKey}
      onContextMenu={(e) => {
        e.preventDefault();
        if (!lane) return;
        const [x, y] = at(e);
        const i = segmentAt(lane.points, bOf(x));
        setMenu(i >= 0 ? { x, y, index: i } : null);
      }}
    >
      {shownRange && (
        <rect className="auto-range" x={xOf(Math.min(shownRange.from, shownRange.to))} y={0} width={Math.abs(shownRange.to - shownRange.from) * pxPerBeat} height={h} />
      )}
      {line && <polyline className={`auto-line${lane ? "" : " is-unset"}`} points={line} />}
      {(lane || fresh.length > 0) &&
        order.map(({ p, i }) => {
          const x = xOf(p.beat);
          if (x < -6 || x > width + 6) return null;
          const dragging = drag?.kind === "point" && drag.index === i;
          return (
            <circle
              key={i}
              className={`auto-point${dragging ? " is-drag" : ""}`}
              cx={x}
              cy={yOf(p.value)}
              r={3.5}
              tabIndex={0}
              role="slider"
              aria-label={`Point at beat ${fmtBeat(p.beat)}`}
              aria-valuetext={target.format(p.value)}
              aria-valuenow={p.value}
              onPointerDown={(e) => onPointDown(e, i)}
              onKeyDown={(e) => onPointKey(e, i)}
            >
              <title>{`${target.format(p.value)} at beat ${fmtBeat(p.beat)} (drag to move, double-click to type, right-click to remove)`}</title>
            </circle>
          );
        })}
      {readout && (
        <text className="auto-readout" x={Math.min(width - 60, readout.x + 8)} y={Math.max(10, readout.y - 6)}>
          {readout.text}
        </text>
      )}
      <line ref={head} className="auto-playhead" x1={0} x2={0} y1={0} y2={h} />
      {menu && lane && lane.points[menu.index] && (
        <g className="auto-shape-menu" role="menu" aria-label="Segment shape" transform={`translate(${Math.min(width - 300, Math.max(0, menu.x - 150))},${Math.max(0, Math.min(h - 18, menu.y - 9))})`}>
          {SEGMENT_SHAPES.map((s, j) => {
            const on = (lane.points[menu.index].shape ?? "linear") === s.shape;
            return (
              <g
                key={s.shape}
                role="menuitemradio"
                aria-checked={on}
                aria-label={s.label}
                transform={`translate(${j * 60},0)`}
                onPointerDown={(e) => {
                  e.stopPropagation();
                  commit(setShape(lane, menu.index, s.shape));
                  setMenu(null);
                }}
              >
                <rect className={`auto-shape-item${on ? " is-on" : ""}`} width={58} height={18} rx={3} />
                <text x={29} y={12.5} textAnchor="middle">
                  {s.label}
                </text>
              </g>
            );
          })}
        </g>
      )}
    </svg>
  );
}
