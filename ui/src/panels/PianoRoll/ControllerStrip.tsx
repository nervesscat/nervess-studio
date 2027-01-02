// The piano roll's controller lane: picked at the velocity lane's header, it opens under the
// velocity lane (stacked) and edits one of the clip's controller curves with a pencil, a line,
// a curve or by its points. Every gesture is one `set_controller_lane` command (one undo step)
// sent on pointer-up; the gesture's preview shows until the studio answers.

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Clip, ControlPoint } from "../../api/types";
import { onFrame } from "../../components";
import { currentBeat, useStudio } from "../../store";
import * as cl from "./controllerLane";
import { readPalette, type Palette } from "./draw";
import { drawLane } from "./drawController";
import * as g from "./geometry";
import "./controllers.css";

export type LaneTool = "pencil" | "line" | "curve" | "points";

/** The lane's settings, kept with the roll's other preferences (they outlive clip switches). */
export interface LanePrefs {
  /** "velocity" (no controller lane open) or a controller key ("pitch_bend", "cc:1"). */
  lane: cl.LaneChoice;
  tool: LaneTool;
  shape: cl.CurveShape;
  /** The lane's height in CSS px (dragged at its top edge). */
  height: number;
}

export const DEFAULT_LANE_PREFS: LanePrefs = { lane: "velocity", tool: "pencil", shape: "exp", height: 96 };
export const MIN_H = 40;
const MAX_H = 320;
/** The curve tool's bend before Alt changes it. */
const DEFAULT_BEND = 3;

/** What an open lane leaves the note grid, in px: in a short roll the velocity lane goes, then the lane shrinks. */
const MIN_GRID = 96;

/**
 * How an open lane shares `total` px (ruler, notes, velocity and the lane) with the roll: whether
 * the velocity lane still has room, and the tallest the controller lane may be. `automation`: the
 * automation lane is open too (its height is not in `total`).
 */
export function laneRoom(total: number, prefs: LanePrefs, automation = false): { velocity: boolean; max: number } {
  const open = !!cl.parseControllerKey(prefs.lane);
  if ((!open && !automation) || total <= 0) return { velocity: true, max: MAX_H };
  const velocity = total - (open ? prefs.height : 0) - g.RULER_H - g.VEL_H >= MIN_GRID;
  const max = total - g.RULER_H - MIN_GRID - (velocity ? g.VEL_H : 0);
  return { velocity, max: Math.min(MAX_H, Math.max(MIN_H, max)) };
}

/** The lane picker: at the velocity lane's header, or in the open controller lane's bar. */
export function LaneSelect({ clip, lane, onPick, inBar }: { clip: Clip; lane: cl.LaneChoice; onPick: (l: cl.LaneChoice) => void; inBar?: boolean }) {
  const options = cl.laneOptions(clip, lane);
  const index = Math.max(0, options.findIndex((o) => o.value === lane));
  return (
    <select
      className={`w-select ${inBar ? "pr-cc-name" : "pr-lane-select"}`}
      aria-label="Controller lane"
      title="Lane under the notes: velocity, or a controller (● has data)"
      value={index}
      style={inBar ? undefined : { bottom: g.VEL_H - 22 }}
      onChange={(e) => {
        const o = options[Number(e.target.value)];
        if (!o) return;
        if (o.value !== "cc?") return onPick(o.value);
        // Any CC: the first number without a lane, editable in the lane's header.
        const taken = new Set(options.map((x) => x.value));
        let n = 2;
        while (n < 127 && taken.has(`cc:${n}`)) n++;
        onPick(`cc:${n}`);
      }}
      onKeyDown={(e) => e.stopPropagation()}
    >
      {options.map((o, i) => (
        <option key={o.value} value={i}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

interface Gesture {
  kind: "pencil" | "line" | "curve" | "move" | "marquee" | "erase" | "resize";
  x: number;
  y: number;
  moved: boolean;
  /** The lane's points when the gesture began. */
  base: ControlPoint[];
  /** Pencil samples, in drawing order. */
  samples: ControlPoint[];
  /** move: the dragged point's index and the selection moved with it. */
  anchor: number;
  sel: Set<number>;
  /** curve: the bend, and where Alt was pressed (the end point holds while it is down). */
  bend: number;
  alt: { y: number; bend: number; x: number; yEnd: number } | null;
  /** The latest preview (what pointer-up commits). */
  preview: ControlPoint[] | null;
  height: number;
}

interface StripProps {
  clip: Clip;
  view: g.View;
  setView: (f: (v: g.View) => g.View) => void;
  /** The roll's snap step in beats (0 = off) and beats per bar. */
  grid: number;
  bar: number;
  color: string;
  clipLength: number;
  prefs: LanePrefs;
  setPrefs: (p: Partial<LanePrefs>) => void;
  /** The tallest the lane may be (laneRoom). */
  max: number;
}

/** The open controller lane, under the roll (nothing while the picker says Velocity). */
export function ControllerStrip(props: StripProps) {
  const controller = cl.parseControllerKey(props.prefs.lane);
  if (!controller) return null;
  return <Strip key={props.prefs.lane} {...props} controllerKey={props.prefs.lane} />;
}

function Strip({ clip, view, setView, grid, bar, color, clipLength, prefs, setPrefs, max, controllerKey }: StripProps & { controllerKey: string }) {
  const controller = useMemo(() => cl.parseControllerKey(controllerKey)!, [controllerKey]);
  const run = useStudio((s) => s.run);
  const playing = useStudio((s) => s.transport.playing);
  const position = useStudio((s) => s.transport.position_beats);
  const committed = cl.lanePoints(clip, controller);

  const canvas = useRef<HTMLCanvasElement>(null);
  const palette = useRef<Palette | null>(null);
  const gesture = useRef<Gesture | null>(null);
  const holdTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [preview, setPreview] = useState<ControlPoint[] | null>(null);
  const [selected, setSelected] = useState<Set<number>>(() => new Set());
  const [marquee, setMarquee] = useState<g.Rect | null>(null);
  const [hover, setHover] = useState<{ y: number; value: number } | null>(null);
  const [liveH, setLiveH] = useState<number | null>(null);
  const height = Math.min(max, liveH ?? prefs.height);
  const points = preview ?? committed;
  // What the next edit starts from: a held preview (an edit the studio has not answered yet)
  // over the clip's lane, so quick edits in a row build on each other rather than on stale data.
  const latest = gesture.current ? committed : points;
  const box: cl.LaneBox = { top: 0, height };
  const toScreen: cl.ToScreen = (p) => ({ x: g.beatToX(p.beat, view), y: cl.valueToY(p.value, controller, box) });

  // The studio's answer replaces the held preview; a changed lane drops a stale selection.
  useEffect(() => {
    if (!gesture.current) setPreview(null);
    setSelected((s) => (s.size && [...s].some((i) => i >= committed.length) ? new Set() : s));
  }, [committed]);
  useEffect(() => () => clearTimeout(holdTimer.current), []);

  const commit = (next: ControlPoint[], base: ControlPoint[]) => {
    if (cl.samePoints(next, base)) return setPreview(null);
    setPreview(next);
    clearTimeout(holdTimer.current);
    holdTimer.current = setTimeout(() => setPreview(null), 1500);
    void run(cl.setLaneCommand(clip.id, controller, next));
  };

  // ---- Paint ----
  const paint = () => {
    const cv = canvas.current;
    if (!cv || view.width === 0 || height <= 0) return;
    const dpr = window.devicePixelRatio || 1;
    const w = Math.round(view.width * dpr);
    const h = Math.round(height * dpr);
    if (cv.width !== w || cv.height !== h) {
      cv.width = w;
      cv.height = h;
    }
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    palette.current ??= readPalette(cv);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const beat = (playing ? currentBeat() : position) - clip.start;
    drawLane(
      ctx,
      {
        view,
        height,
        controller,
        label: cl.controllerLabel(controller),
        points,
        selected,
        color,
        clipLength,
        grid,
        bar,
        playhead: beat >= 0 && beat <= clipLength ? beat : null,
        marquee,
        hover,
      },
      palette.current,
    );
  };
  const paintRef = useRef(paint);
  paintRef.current = paint;
  useLayoutEffect(() => paint());
  useEffect(() => (playing ? onFrame(() => paintRef.current()) : undefined), [playing]);

  // Wheel: scroll the roll in time (Ctrl zooms), like its own lanes.
  useEffect(() => {
    const cv = canvas.current;
    if (!cv) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const x = e.clientX - cv.getBoundingClientRect().left;
      const unit = e.deltaMode === 1 ? 16 : 1;
      const d = (e.deltaY || e.deltaX) * unit;
      setView((v) => {
        if (e.ctrlKey || e.metaKey) {
          const at = Math.max(x, g.KEYS_W);
          const beat = g.xToBeat(at, v);
          const beatPx = Math.min(960, Math.max(6, v.beatPx * Math.exp(-d * 0.0015)));
          return g.clampView({ ...v, beatPx, scrollBeat: beat - (at - g.KEYS_W) / beatPx });
        }
        return g.clampView({ ...v, scrollBeat: v.scrollBeat + d / v.beatPx });
      });
    };
    cv.addEventListener("wheel", onWheel, { passive: false });
    return () => cv.removeEventListener("wheel", onWheel);
  }, [setView]);

  // ---- Pointer ----
  const at = (e: { clientX: number; clientY: number }): [number, number] => {
    const r = canvas.current!.getBoundingClientRect();
    return [e.clientX - r.left, e.clientY - r.top];
  };
  const beatAt = (x: number, snap: boolean) => Math.max(0, g.snapRound(g.xToBeat(x, view), snap ? grid : 0, bar));
  const valueAt = (y: number) => cl.yToValue(y, controller, box);

  const start = (e: React.PointerEvent, kind: Gesture["kind"], x: number, y: number, more: Partial<Gesture> = {}) => {
    gesture.current = { kind, x, y, moved: false, base: latest, samples: [], anchor: -1, sel: new Set(), bend: DEFAULT_BEND, alt: null, preview: null, height, ...more };
    canvas.current?.setPointerCapture(e.pointerId);
  };

  const onPointerDown = (e: React.PointerEvent) => {
    canvas.current?.focus({ preventScroll: true });
    const [x, y] = at(e);
    if (x < g.KEYS_W) return;
    const hit = cl.hitPoint(latest, x, y, toScreen);
    if (e.button === 2) {
      // Right-click a point: delete it (or the selection it is in); right-drag: erase a span.
      if (hit >= 0) {
        const kill = selected.has(hit) ? selected : new Set([hit]);
        setSelected(new Set());
        return commit(cl.removePoints(latest, kill), latest);
      }
      return start(e, "erase", x, y);
    }
    if (e.button !== 0) return;
    const snap = !e.altKey;
    const tool = prefs.tool;
    if (tool === "points" || (hit >= 0 && tool !== "pencil")) {
      if (hit >= 0) {
        let sel = selected;
        if (e.shiftKey) {
          sel = new Set(selected);
          if (sel.has(hit)) sel.delete(hit);
          else sel.add(hit);
          setSelected(sel);
          if (!sel.has(hit)) return;
        } else if (!selected.has(hit)) {
          sel = new Set([hit]);
          setSelected(sel);
        }
        return start(e, "move", x, y, { anchor: hit, sel });
      }
      if (!e.shiftKey) setSelected(new Set());
      return start(e, "marquee", x, y, { sel: e.shiftKey ? new Set(selected) : new Set() });
    }
    setSelected(new Set());
    if (tool === "pencil") {
      const samples = [{ beat: g.xToBeat(x, view), value: valueAt(y) }];
      const step = snap ? cl.strokeStep(grid) : cl.FINE_STEP;
      const next = cl.applyStroke(latest, samples, step);
      setPreview(next);
      return start(e, "pencil", x, y, { samples, preview: next });
    }
    start(e, tool, x, y);
  };

  const onPointerMove = (e: React.PointerEvent) => {
    const [x, y] = at(e);
    const d = gesture.current;
    if (!d) {
      if (x >= g.KEYS_W) {
        setHover({ y, value: valueAt(y) });
        const hit = cl.hitPoint(latest, x, y, toScreen) >= 0;
        canvas.current!.style.cursor = hit && prefs.tool !== "pencil" ? "move" : "crosshair";
      } else setHover(null);
      return;
    }
    if (d.kind === "resize") return;
    if (!d.moved && Math.abs(x - d.x) + Math.abs(y - d.y) < 3 && d.kind !== "pencil") return;
    d.moved = true;
    const snap = !e.altKey;
    setHover({ y, value: valueAt(y) });
    const show = (ps: ControlPoint[]) => {
      d.preview = ps;
      setPreview(ps);
    };
    switch (d.kind) {
      case "pencil": {
        // Fill in between pointer events so a fast stroke leaves no gaps.
        const last = d.samples[d.samples.length - 1];
        const b = g.xToBeat(x, view);
        const v = valueAt(y);
        const step = snap ? cl.strokeStep(grid) : cl.FINE_STEP;
        const n = Math.min(64, Math.ceil(Math.abs(b - last.beat) / step));
        for (let i = 1; i <= n; i++) d.samples.push({ beat: last.beat + ((b - last.beat) * i) / n, value: last.value + ((v - last.value) * i) / n });
        if (!n) d.samples.push({ beat: b, value: v });
        show(cl.applyStroke(d.base, d.samples, step));
        return;
      }
      case "line": {
        const b0 = beatAt(d.x, snap);
        const b1 = beatAt(x, snap);
        show(cl.replaceSpan(d.base, b0, b1, cl.linePoints(b0, valueAt(d.y), b1, valueAt(y))));
        return;
      }
      case "curve": {
        // Alt held: the end stays put and moving up or down bends the curve.
        let ex = x;
        let ey = y;
        if (e.altKey) {
          d.alt ??= { y, bend: d.bend, x, yEnd: y };
          d.bend = Math.max(-12, Math.min(12, d.alt.bend + (d.alt.y - y) / 12));
          ex = d.alt.x;
          ey = d.alt.yEnd;
        } else if (d.alt) {
          d.alt = null;
        }
        const snapCurve = !e.shiftKey;
        const b0 = beatAt(d.x, snapCurve);
        const b1 = beatAt(ex, snapCurve);
        const pts = cl.curvePoints(b0, valueAt(d.y), b1, valueAt(ey), prefs.shape, d.bend, cl.strokeStep(grid) / 2);
        show(cl.replaceSpan(d.base, b0, b1, pts));
        return;
      }
      case "erase": {
        const [a, b] = [g.xToBeat(Math.min(d.x, x), view), g.xToBeat(Math.max(d.x, x), view)];
        setMarquee({ x0: d.x, y0: 0, x1: x, y1: height });
        show(d.base.filter((p) => p.beat < a || p.beat > b));
        return;
      }
      case "marquee": {
        const r = { x0: d.x, y0: d.y, x1: x, y1: y };
        setMarquee(r);
        setSelected(new Set([...d.sel, ...cl.pointsInRect(d.base, r, toScreen)]));
        return;
      }
      case "move": {
        const a = d.base[d.anchor];
        const raw = a.beat + (x - d.x) / view.beatPx;
        const dBeat = (snap ? g.snapRound(raw, grid, bar) : raw) - a.beat;
        const dValue = valueAt(y) - valueAt(d.y);
        const moved = cl.movePoints(d.base, d.sel, e.shiftKey ? 0 : dBeat, dValue, controller);
        show(moved.points);
        setSelected(moved.selected);
        return;
      }
    }
  };

  const onPointerUp = (e: React.PointerEvent) => {
    const d = gesture.current;
    gesture.current = null;
    if (canvas.current?.hasPointerCapture(e.pointerId)) canvas.current.releasePointerCapture(e.pointerId);
    if (!d) return;
    setMarquee(null);
    const [x, y] = at(e);
    switch (d.kind) {
      case "pencil":
        return commit(d.preview ?? d.base, d.base);
      case "line":
      case "curve":
      case "erase":
      case "move":
        if (!d.moved || !d.preview) {
          setPreview(null);
          // A click with the line or curve tool adds a point, like the pencil's.
          if (!d.moved && (d.kind === "line" || d.kind === "curve")) {
            const { points } = cl.addPoint(d.base, { beat: beatAt(x, !e.altKey), value: valueAt(y) });
            commit(points, d.base);
          }
          if (!d.moved && d.kind === "move" && !e.shiftKey) setSelected(new Set([d.anchor]));
          return;
        }
        return commit(d.preview, d.base);
      case "marquee":
        // A click on empty space with the points tool adds a point there.
        if (!d.moved) {
          const { points, index } = cl.addPoint(d.base, { beat: beatAt(x, !e.altKey), value: valueAt(y) });
          setSelected(new Set([index]));
          commit(points, d.base);
        }
        return;
    }
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if ((e.key === "Delete" || e.key === "Backspace") && selected.size) {
      // Handled here, so the roll's own Delete (notes) leaves the notes alone.
      e.preventDefault();
      e.stopPropagation();
      const kill = selected;
      setSelected(new Set());
      commit(cl.removePoints(latest, kill), latest);
    } else if (e.key === "Escape" && selected.size) {
      e.preventDefault();
      setSelected(new Set());
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
      e.preventDefault();
      e.stopPropagation();
      setSelected(new Set(latest.map((_, i) => i)));
    }
  };

  // ---- Height: drag the lane's top edge ----
  const onResizeDown = (e: React.PointerEvent) => {
    e.preventDefault();
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    const y0 = e.clientY;
    const h0 = height;
    const move = (ev: PointerEvent) => setLiveH(Math.round(Math.min(max, Math.max(MIN_H, h0 + y0 - ev.clientY))));
    const off = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
    };
    const cancel = () => {
      off();
      setLiveH(null);
    };
    const up = (ev: PointerEvent) => {
      off();
      setPrefs({ height: Math.round(Math.min(max, Math.max(MIN_H, h0 + y0 - ev.clientY))) });
      setLiveH(null);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
  };

  const tools: [LaneTool, string, string][] = [
    ["pencil", "✎", "Pencil: draw freehand (thinned to the snap; Alt: finer)"],
    ["line", "╱", "Line: drag a straight ramp over the points under it"],
    ["curve", "⌒", "Curve: drag a curved ramp; hold Alt and move up or down to bend it (Shift: no snap)"],
    ["points", "◇", "Points: click to add, drag to move, drag a marquee to select; right-click or Delete removes"],
  ];
  const isCc = controller.type === "cc";
  return (
    <div className="pr-cc" data-testid="controller-strip">
      <div className="pr-cc-resize" title="Drag to resize the lane" onPointerDown={onResizeDown} />
      <div className="pr-toolbar pr-cc-bar">
        <LaneSelect clip={clip} lane={prefs.lane} onPick={(lane) => setPrefs({ lane })} inBar />
        {isCc && (
          <label className="pr-field">
            CC
            <input
              className="w-number pr-cc-number"
              type="number"
              min={0}
              max={127}
              aria-label="CC number"
              value={controller.number}
              onKeyDown={(e) => e.stopPropagation()}
              onChange={(e) => {
                const n = Math.round(Number(e.target.value));
                if (Number.isFinite(n) && n >= 0 && n <= 127) setPrefs({ lane: `cc:${n}` });
              }}
            />
          </label>
        )}
        <span className="pr-sep" />
        <div className="pr-tools" role="radiogroup" aria-label="Lane tool">
          {tools.map(([t, icon, title]) => (
            <button
              key={t}
              role="radio"
              aria-checked={prefs.tool === t}
              aria-label={`Lane ${t}`}
              className={`pr-tool${prefs.tool === t ? " is-on" : ""}`}
              title={title}
              onClick={() => setPrefs({ tool: t })}
            >
              {icon}
            </button>
          ))}
        </div>
        {prefs.tool === "curve" && (
          <div className="pr-tools" role="radiogroup" aria-label="Curve shape">
            {(
              [
                ["exp", "Exp", "Exponential"],
                ["s", "S", "S-curve"],
              ] as const
            ).map(([s, text, title]) => (
              <button key={s} role="radio" aria-checked={prefs.shape === s} className={`pr-btn${prefs.shape === s ? " is-on" : ""}`} title={title} onClick={() => setPrefs({ shape: s })}>
                {text}
              </button>
            ))}
          </div>
        )}
        <span className="pr-fill" />
        <span className="pr-count">{committed.length ? `${committed.length} pts` : "empty"}</span>
        <button className="pr-btn" title="Remove this lane's curve" disabled={!committed.length} onClick={() => commit([], committed)}>
          Clear
        </button>
        <button className="pr-btn" title="Close the lane (back to velocity only)" aria-label="Close controller lane" onClick={() => setPrefs({ lane: "velocity" })}>
          ×
        </button>
      </div>
      <div className="pr-cc-wrap" style={{ height }}>
        <canvas
          ref={canvas}
          tabIndex={0}
          style={{ width: view.width, height }}
          data-testid="controller-lane"
          data-controller={controllerKey}
          data-beat-px={view.beatPx}
          data-scroll-beat={view.scrollBeat}
          data-height={height}
          data-pad={cl.LANE_PAD}
          data-point-count={committed.length}
          data-selected-count={selected.size}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={() => {
            gesture.current = null;
            setMarquee(null);
            setPreview(null);
          }}
          onPointerLeave={() => !gesture.current && setHover(null)}
          onKeyDown={onKeyDown}
          onContextMenu={(e) => e.preventDefault()}
        />
      </div>
    </div>
  );
}
