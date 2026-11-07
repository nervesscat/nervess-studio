import { useEffect, useMemo, useRef, useState } from "react";
import type { AutomationPoint, Command } from "../api/types";
import { onFrame, Select, Toggle } from "../components";
import { currentBeat, useStudio } from "../store";
import { LaneEditor } from "./LaneEditor";
import { laneOf, laneTargets, masterTargets, valueAt, type LaneTarget } from "./model";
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
 * every lane the track has, plus any target picked from "+ Lane". A lane starts with its first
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
            options={[{ value: "", label: "+ Lane…" }, ...free.map((t) => ({ value: t.key, label: t.label }))]}
            onChange={(k) => k && addPending(k)}
          />
        )}
        <span className="auto-hint">
          click: point · drag: move · right-click: delete · ctrl-drag: curve · shift-drag: select, then ctrl+c/x/v, del
        </span>
      </div>
      {open && (
        <div className="auto-rows" style={{ maxHeight: LANE_H * 4 + 2 }}>
          {shown.length === 0 && <div className="auto-empty">No automation on {onMaster ? "the master" : track!.name}. Pick a target from “+ Lane”.</div>}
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
                <LaneEditor lane={lane} target={t} width={width} height={LANE_H} pxPerBeat={pxPerBeat} scrollX={scrollX} step={step} run={exec} />
              </div>
            );
          })}
        </div>
      )}
    </div>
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
      }),
    [lane, target],
  );
  return <span ref={el} className="auto-row-value mono" title="Value at the playhead" />;
}
