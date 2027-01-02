import { useMemo, useRef, useState } from "react";
import type { AutomationPoint, Clip, Track } from "../../api/types";
import { Select, Toggle } from "../../components";
import { useStudio } from "../../store";
import { addPoint, automatedKeys, curveFromDrag, laneOf, laneTargets, movePoint, pointsInClip, removePoint, secondPress, segmentAt, setCurve, valueAt } from "./automation";
import { askPointValue } from "../../automation/askValue";
import { LANE_HINT } from "../../automation/hint";
import { KEYS_W, snapRound, type View } from "./geometry";

const LANE_H = 64;
const PAD = 6;
const OPEN_KEY = "nervess.pr.automation";

function savedOpen(): boolean {
  try {
    return localStorage.getItem(OPEN_KEY) === "1";
  } catch {
    return false;
  }
}

interface Props {
  clip: Clip;
  track: Track | undefined;
  view: View;
  /** Snap in beats (0 = off). */
  grid: number;
  /** Beats per bar at the clip. */
  bar: number;
}

interface DragState {
  index: number;
  beat: number;
  value: number;
  moved: boolean;
  /** A new point (after the last): added when it is let go. The beat it began on. */
  added?: number;
}

/**
 * An automation lane under the piano roll, in the clip's time: the track's volume or pan, or
 * any param of its devices. Click to add a breakpoint, drag one to move it, right-click or
 * Delete to remove it; arrow keys move the focused point. Each gesture is one command.
 */
export function AutomationLane({ clip, track, view, grid, bar }: Props) {
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const run = useStudio((s) => s.run);
  const [open, setOpenState] = useState(savedOpen);
  const [picked, setPicked] = useState<string | null>(null);
  const [drag, setDrag] = useState<DragState | null>(null);
  /** A segment being bent (Ctrl-drag): its point, where the drag began, and the curve so far. */
  const [bend, setBend] = useState<{ index: number; y0: number; start: number; curve: number; moved: boolean } | null>(null);
  const svg = useRef<SVGSVGElement>(null);
  // The point last pressed, and whether twice in a row: a double click that made one asks nothing.
  const pressed = useRef<{ index: number; twice: boolean } | null>(null);
  const lastAdd = useRef<{ x: number; y: number; at: number } | null>(null);

  const targets = useMemo(() => (track ? laneTargets(track, devices, project?.tracks) : []), [track, devices, project?.tracks]);
  const automated = project ? automatedKeys(project, targets) : new Set<string>();
  // The picked target, else the first one already automated, else volume.
  const target = targets.find((t) => t.key === picked) ?? targets.find((t) => automated.has(t.key)) ?? targets[0];
  const lane = project && target ? laneOf(project, target.target) : null;

  const setOpen = (o: boolean) => {
    setOpenState(o);
    try {
      localStorage.setItem(OPEN_KEY, o ? "1" : "0");
    } catch {
      // storage unavailable: the choice lasts until reload
    }
  };

  const header = (
    <div className="pr-auto-head">
      <button type="button" className="pr-auto-fold" aria-expanded={open} onClick={() => setOpen(!open)} title="Show or hide the automation lane">
        {open ? "▾" : "▸"} Automation
      </button>
      {open && target && (
        <>
          <Select
            value={target.key}
            title="Automated parameter"
            options={[...targets]
              .sort((a, b) => Number(automated.has(b.key)) - Number(automated.has(a.key)))
              .map((t) => (automated.has(t.key) ? { value: t.key, label: `● ${t.label}`, group: "Automated" } : { value: t.key, label: t.label, group: t.group }))}
            onChange={setPicked}
          />
          {lane && (
            <Toggle
              on={lane.enabled}
              label={lane.enabled ? "On" : "Off"}
              wide
              title="A lane that is off keeps its points; the parameter plays its own value"
              onChange={(enabled) => void run({ type: "set_automation_enabled", lane: lane.id, enabled })}
            />
          )}
          <span className="pr-auto-hint">{lane ? `${lane.points.length} point${lane.points.length === 1 ? "" : "s"}` : "Click the lane to start automating"}</span>
        </>
      )}
    </div>
  );
  if (!open || !target || !track) return <div className="pr-auto">{header}</div>;

  const h = LANE_H;
  const yOf = (v: number) => PAD + (1 - target.toNorm(v)) * (h - 2 * PAD);
  const vOf = (y: number) => target.fromNorm(1 - (y - PAD) / (h - 2 * PAD));
  const xOf = (beat: number) => KEYS_W + (beat - view.scrollBeat) * view.beatPx;
  const bOf = (x: number) => view.scrollBeat + (x - KEYS_W) / view.beatPx;
  const at = (e: { clientX: number; clientY: number }) => {
    const r = svg.current!.getBoundingClientRect();
    return [e.clientX - r.left, e.clientY - r.top] as const;
  };
  const snap = (beat: number, free: boolean) => Math.max(0, Math.min(clip.length, free ? beat : snapRound(beat, grid, bar)));

  const fresh = drag?.added !== undefined ? [{ beat: clip.start + drag.beat, value: drag.value }] : [];
  const shown = [...pointsInClip(lane, clip.start, clip.length), ...(drag && fresh.length ? [{ index: drag.index, beat: drag.beat, value: drag.value }] : [])].map((p) => (drag && drag.index === p.index ? { ...p, beat: drag.beat, value: drag.value } : p));
  // The line across the visible part of the clip, sampled so curves show.
  const points: AutomationPoint[] = lane || fresh.length
    ? [...(lane?.points ?? []), ...fresh].map((p, i) => (drag && drag.index === i ? { ...p, beat: clip.start + drag.beat, value: drag.value } : bend?.index === i ? { ...p, curve: bend.curve } : p)).sort((a, b) => a.beat - b.beat)
    : [];
  const from = Math.max(0, view.scrollBeat);
  const to = Math.min(clip.length, bOf(view.width));
  const steps = Math.max(2, Math.min(400, Math.ceil(((to - from) * view.beatPx) / 3)));
  const line =
    to > from
      ? Array.from({ length: steps + 1 }, (_, i) => {
          const b = from + ((to - from) * i) / steps;
          return `${xOf(b).toFixed(1)},${yOf(valueAt(points, clip.start + b, target.current)).toFixed(1)}`;
        }).join(" ")
      : "";

  const commit = (cmd: ReturnType<typeof addPoint>) => void run(cmd);

  /** Types the value of a point. */
  const typeValue = async (index: number) => {
    const p = lane?.points[index];
    if (!lane || !p) return;
    const value = await askPointValue(target, p.value, p.beat);
    if (value !== null) commit(movePoint(lane, index, { beat: p.beat, value, curve: p.curve ?? 0 }));
  };
  const onBackground = (e: React.PointerEvent<SVGSVGElement>) => {
    if (e.button !== 0) return;
    pressed.current = null;
    const [x, y] = at(e);
    if (x < KEYS_W) return;
    if ((e.ctrlKey || e.metaKey) && lane) {
      const index = segmentAt(lane.points, clip.start + bOf(x));
      if (index < 0) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      const start = lane.points[index].curve ?? 0;
      return setBend({ index, y0: y, start, curve: start, moved: false });
    }
    if (secondPress(lastAdd, x, y)) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const beat = snap(bOf(x), e.altKey);
    setDrag({ index: lane?.points.length ?? 0, beat, value: vOf(Math.max(PAD, Math.min(h - PAD, y))), moved: false, added: beat });
  };

  const onPointDown = (e: React.PointerEvent, index: number, beat: number, value: number) => {
    e.stopPropagation();
    if (!lane) return;
    if (e.button === 2) return commit(removePoint(lane, index));
    if (e.button !== 0) return;
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    pressed.current = { index, twice: pressed.current?.index === index };
    setDrag({ index, beat, value, moved: false });
  };

  const onMove = (e: React.PointerEvent) => {
    const [x, y] = at(e);
    if (bend && lane) {
      const [a, b] = [lane.points[bend.index], lane.points[bend.index + 1]];
      if (b && (bend.moved || Math.abs(y - bend.y0) >= 2)) setBend({ ...bend, curve: curveFromDrag(bend.start, y - bend.y0, target.toNorm(b.value) > target.toNorm(a.value)), moved: true });
      return;
    }
    if (!drag) return;
    // Shift keeps the point on its beat, as in the playlist's lanes.
    setDrag({ ...drag, beat: e.shiftKey && (drag.added !== undefined || lane) ? (drag.added ?? lane!.points[drag.index].beat - clip.start) : snap(bOf(x), e.altKey), value: vOf(Math.max(PAD, Math.min(h - PAD, y))), moved: true });
  };

  const onUp = () => {
    // A Ctrl-click that did not drag makes the segment straight again.
    if (bend && lane && (bend.moved || bend.start !== 0)) commit(setCurve(lane, bend.index, bend.moved ? bend.curve : 0));
    setBend(null);
    if (drag?.added !== undefined) commit(addPoint(lane, target.target, { beat: clip.start + drag.beat, value: drag.value, curve: 0 }));
    else if (drag?.moved && lane) commit(movePoint(lane, drag.index, { beat: clip.start + drag.beat, value: drag.value, curve: lane.points[drag.index]?.curve ?? 0 }));
    setDrag(null);
  };

  const onKey = (e: React.KeyboardEvent, index: number) => {
    if (!lane) return;
    const p = lane.points[index];
    const step = e.shiftKey ? 0.1 : 0.02;
    let next: { beat: number; value: number } | null = null;
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      const n = Math.max(0, Math.min(1, target.toNorm(p.value) + (e.key === "ArrowUp" ? step : -step)));
      next = { beat: p.beat, value: target.fromNorm(n) };
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      const d = (grid || 0.25) * (e.key === "ArrowRight" ? 1 : -1);
      next = { beat: clip.start + Math.max(0, Math.min(clip.length, p.beat - clip.start + d)), value: p.value };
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

  const end = xOf(clip.length);
  return (
    <div className="pr-auto">
      {header}
      <svg
        ref={svg}
        className={`pr-auto-lane${lane && !lane.enabled ? " is-off" : ""}`}
        width={view.width}
        height={h}
        role="group"
        aria-label={`Automation of ${target.label}`}
        data-hint={LANE_HINT}
        data-testid="automation-lane"
        data-beat-px={view.beatPx}
        data-scroll-beat={view.scrollBeat}
        onPointerDown={onBackground}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={() => {
          setDrag(null);
          setBend(null);
          lastAdd.current = null; // nothing was added: a press at the same place is a new one
        }}
        onContextMenu={(e) => e.preventDefault()}
      >
        <rect className="pr-auto-bg" x={KEYS_W} y={0} width={Math.max(0, Math.min(end, view.width) - KEYS_W)} height={h} />
        <text className="pr-auto-max" x={4} y={12}>
          {target.format(target.fromNorm(1))}
        </text>
        <text className="pr-auto-min" x={4} y={h - 4}>
          {target.format(target.fromNorm(0))}
        </text>
        {line && <polyline className={`pr-auto-line${lane ? "" : " is-unset"}`} points={line} />}
        {shown.map((p) => {
          const x = xOf(p.beat);
          if (x < KEYS_W - 4 || x > view.width + 4) return null;
          return (
            <circle
              key={p.index}
              className={`pr-auto-point${drag?.index === p.index ? " is-drag" : ""}`}
              cx={x}
              cy={yOf(p.value)}
              r={4}
              tabIndex={0}
              role="slider"
              aria-label={`Point at beat ${+(p.beat + 1).toFixed(3)}`}
              aria-valuetext={target.format(p.value)}
              aria-valuenow={p.value}
              onPointerDown={(e) => onPointDown(e, p.index, p.beat, p.value)}
              onKeyDown={(e) => onKey(e, p.index)}
              onDoubleClick={(e) => {
                e.stopPropagation();
                if (pressed.current?.twice) void typeValue(p.index);
              }}
            >
              <title>{`${target.format(p.value)} at beat ${+(p.beat + 1).toFixed(3)} (drag to move, double-click to type, right-click to remove)`}</title>
            </circle>
          );
        })}
        {drag && (
          <text className="pr-auto-readout" x={Math.min(view.width - 60, xOf(drag.beat) + 8)} y={Math.max(12, yOf(drag.value) - 6)}>
            {target.format(drag.value)}
          </text>
        )}
      </svg>
    </div>
  );
}
