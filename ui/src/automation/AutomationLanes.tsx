import { useEffect, useMemo, useRef, useState } from "react";
import type { AutomationPoint, Command } from "../api/types";
import { onFrame, Select, Toggle } from "../components";
import { currentBeat, useStudio } from "../store";
import { LaneEditor } from "./LaneEditor";
import { laneOf, laneTargets, masterTargets, pastePoints, valueAt, type LaneTarget } from "./model";
import { SHAPES, shapePoints, type Shape } from "./shapes";
import "./automation.css";

const OPEN_KEY = "nervess.playlist.automation";
const LANE_H = 52;

function savedOpen(): boolean {
  try {
    return localStorage.getItem(OPEN_KEY) !== "0";
  } catch {
    return true;
  }
}

export interface AutomationLanesProps {
  /** Width of the header column, so lanes line up with the playlist's tracks. */
  headerW: number;
  /** Width of the arrangement part. */
  width: number;
  pxPerBeat: number;
  scrollX: number;
  step: (alt: boolean) => number;
}

/**
 * The automation lanes of the selected track (or the master) under the playlist, in its time:
 * every lane the track has, plus any target picked from "+ Automate…". A lane starts with its first
 * point; until then it shows the target's own value as a dashed line.
 */
export function AutomationLanes({ headerW, width, pxPerBeat, scrollX, step }: AutomationLanesProps) {
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const run = useStudio((s) => s.run);
  const [open, setOpenState] = useState(savedOpen);
  const [master, setMaster] = useState(false);
  // Targets picked but not drawn yet, per track (or "master").
  const [pending, setPending] = useState<Record<string, string[]>>({});
  // The range selected in each lane (by target key), for the shape fill.
  const [ranges, setRanges] = useState<Record<string, { from: number; to: number } | null>>({});
  const [rate, setRate] = useState(1);

  const track = project?.tracks.find((t) => t.id === selectedTrack) ?? null;
  const onMaster = master || !track;
  const scope = onMaster ? "master" : String(track!.id);
  const targets = useMemo<LaneTarget[]>(() => {
    if (!project) return [];
    return onMaster ? masterTargets(project.master, devices) : laneTargets(track!, devices, project.tracks);
  }, [project, devices, onMaster, track]);

  if (!project) return null;
  const shown = targets.filter((t) => laneOf(project, t.target) || pending[scope]?.includes(t.key));
  const free = targets.filter((t) => !shown.includes(t));

  const setOpen = (o: boolean) => {
    setOpenState(o);
    try {
      localStorage.setItem(OPEN_KEY, o ? "1" : "0");
    } catch {
      // storage unavailable: the choice lasts until reload
    }
  };
  const addPending = (key: string) => setPending((p) => ({ ...p, [scope]: [...(p[scope] ?? []), key] }));
  const dropPending = (key: string) => setPending((p) => ({ ...p, [scope]: (p[scope] ?? []).filter((k) => k !== key) }));
  const exec = (...c: Command[]) => run(...c);

  return (
    <div className="auto-strip" data-testid="playlist-automation">
      <div className="auto-strip-head">
        <button type="button" className="auto-fold" aria-expanded={open} onClick={() => setOpen(!open)} title="Show or hide the automation lanes">
          {open ? "▾" : "▸"} Automation
        </button>
        <span className="auto-scope">{onMaster ? "Master" : track!.name}</span>
        {track && (
          <Toggle on={master} label="Master" wide title="Show the master's lanes instead of the selected track's" onChange={setMaster} />
        )}
        {open && free.length > 0 && (
          <Select<string>
            value=""
            label="Add an automation lane"
            options={[{ value: "", label: "+ Automate…" }, ...free.map((t) => ({ value: t.key, label: t.short, group: t.group }))]}
            onChange={(k) => k && addPending(k)}
          />
        )}
        <span className="auto-hint">
          click: point · drag: move · right-click: delete · ctrl-drag: curve · shift-drag: select, then ctrl+c/x/v, del or a shape
        </span>
      </div>
      {open && (
        <div className="auto-rows" style={{ maxHeight: LANE_H * 4 + 2 }}>
          {shown.length === 0 && <div className="auto-empty">No automation on {onMaster ? "the master" : track!.name}. Pick what to automate above.</div>}
          {shown.map((t) => {
            const lane = laneOf(project, t.target);
            return (
              <div className="auto-row" key={t.key} style={{ height: LANE_H }}>
                <div className="auto-row-head" style={{ width: headerW }}>
                  <span className="auto-row-name" title={t.label}>
                    {t.label}
                  </span>
                  <span className="auto-row-ctl">
                    <LiveValue target={t} lane={lane?.enabled ? lane.points : null} />
                    {ranges[t.key] && (
                      <ShapeFill
                        rate={rate}
                        setRate={setRate}
                        onShape={(shape) => {
                          const r = ranges[t.key]!;
                          // The wave spans what the range's points span, else the whole lane height.
                          const inRange = (lane?.points ?? []).filter((p) => p.beat >= r.from && p.beat <= r.to).map((p) => t.toNorm(p.value));
                          const spread = inRange.length ? Math.max(...inRange) - Math.min(...inRange) : 0;
                          const [lo, hi] = spread > 0.05 ? [Math.min(...inRange), Math.max(...inRange)] : [0, 1];
                          const pts = shapePoints({ shape, from: r.from, to: r.to, period: rate, lo, hi, seed: Math.round(r.from * 97) + 1 }).map((p) => ({
                            ...p,
                            beat: p.beat - r.from,
                            value: t.fromNorm(p.value),
                          }));
                          const cmd = pastePoints(lane, t.target, pts, r.from);
                          if (cmd) void exec(cmd);
                        }}
                      />
                    )}
                    {lane && (
                      <Toggle
                        on={lane.enabled}
                        label={lane.enabled ? "On" : "Off"}
                        wide
                        title="A lane that is off keeps its points; the target plays its own value"
                        onChange={(enabled) => void exec({ type: "set_automation_enabled", lane: lane.id, enabled })}
                      />
                    )}
                    <button
                      type="button"
                      className="icon-btn"
                      title={lane ? "Remove this lane and its points" : "Hide this lane"}
                      onClick={() => {
                        dropPending(t.key);
                        if (lane) void exec({ type: "remove_automation_lane", lane: lane.id });
                      }}
                    >
                      ✕
                    </button>
                  </span>
                </div>
                <LaneEditor lane={lane} target={t} width={width} height={LANE_H} pxPerBeat={pxPerBeat} scrollX={scrollX} step={step} run={exec} onRange={(r) => setRanges((m) => (m[t.key] === r ? m : { ...m, [t.key]: r }))} />
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

const RATES = [0.25, 0.5, 1, 2, 4, 8, 16];
const rateLabel = (b: number) => (b < 1 ? `1/${Math.round(4 / b)}` : b === 1 ? "1 beat" : `${b} beats`);

/** Fills the lane's selected range with an LFO shape or a ramp, at a rate, as one command. */
function ShapeFill({ rate, setRate, onShape }: { rate: number; setRate: (r: number) => void; onShape: (s: Shape) => void }) {
  return (
    <>
      <Select<string> value="" label="Fill the selected range with a shape" options={[{ value: "", label: "Shape…" }, ...SHAPES.map((s) => ({ value: s.id, label: s.label }))]} onChange={(v) => v && onShape(v as Shape)} />
      <Select<number> value={rate} label="Cycle length of the shape" options={RATES.map((r) => ({ value: r, label: rateLabel(r) }))} onChange={setRate} />
    </>
  );
}

/** The automated value at the playhead (updated every frame), else the target's own value. */
function LiveValue({ target, lane }: { target: LaneTarget; lane: readonly AutomationPoint[] | null }) {
  const el = useRef<HTMLSpanElement>(null);
  useEffect(
    () =>
      onFrame(() => {
        if (!el.current) return;
        const v = lane && lane.length ? valueAt(lane, currentBeat(), target.current) : target.current;
        const text = target.format(v);
        if (el.current.textContent !== text) el.current.textContent = text;
        return useStudio.getState().transport.playing ? undefined : false;
      }, el.current),
    [lane, target],
  );
  return <span ref={el} className="auto-row-value mono" title="Value at the playhead" />;
}
