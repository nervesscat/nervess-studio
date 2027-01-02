import type { AutomationLane, Track } from "../../api/types";
import { Select } from "../../components";
import { useStudio } from "../../store";
import { describeTarget, laneTargets, targetKey, valueAt } from "./automation";

const INDENT = 12;
/** What the pointer does on a lane, for the status bar while it is over the lane's header. */
const LANE_HINT = "In the lane: click to add a point · Drag: move (Shift: value only) · Double-click: type · Ctrl-drag a segment: bend · Right-click: delete";

interface LaneProps {
  track: Track;
  lane: AutomationLane;
  depth: number;
  height: number;
  /** Beat the value readout shows (the playhead's or the pointer's). */
  beat: number;
}

/** The header of one automation lane: its target, the value now, on/off and remove. */
export function AutomationLaneHeader({ track, lane, depth, height, beat }: LaneProps) {
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const run = useStudio((s) => s.run);
  if (!project) return null;
  const d = describeTarget(project, devices, lane.target);
  const now = valueAt(lane.points, beat, d.range.value);
  return (
    <div
      className={`pl-track pl-auto${lane.enabled ? "" : " is-off"}`}
      style={{ height, paddingLeft: depth * INDENT + 14 }}
      data-testid="automation-header"
      data-hint={LANE_HINT}
      data-lane-id={lane.id}
    >
      <span className="pl-auto-bar" style={{ background: track.color }} />
      <div className="pl-track-main">
        <span className="pl-auto-name" title={d.label}>
          {d.label}
        </span>
        <span className="pl-auto-meta">
          <span className="mono">{d.range.format(now)}</span> · {lane.points.length} {lane.points.length === 1 ? "point" : "points"}
        </span>
      </div>
      <button
        className={`pl-auto-btn${lane.enabled ? " on" : ""}`}
        title={lane.enabled ? "Automation on: click to play the manual value instead" : "Automation off: click to follow the lane"}
        onClick={() => void run({ type: "set_automation_enabled", lane: lane.id, enabled: !lane.enabled })}
      >
        {lane.enabled ? "On" : "Off"}
      </button>
      <button
        className="icon-btn"
        title="Clear the lane's points"
        disabled={!lane.points.length}
        onClick={() => void run({ type: "set_automation_points", lane: lane.id, points: [] })}
      >
        ⌫
      </button>
      <button
        className="icon-btn"
        title="Remove the lane"
        aria-label={`Remove ${d.label} automation`}
        onClick={() => void run({ type: "remove_automation_lane", lane: lane.id })}
      >
        ✕
      </button>
    </div>
  );
}

interface AddProps {
  track: Track;
  depth: number;
  height: number;
}

/** The last row under an open track: pick something to automate. */
export function AutomationAddHeader({ track, depth, height }: AddProps) {
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const run = useStudio((s) => s.run);
  if (!project) return null;
  const used = new Set((project.automation ?? []).map((l) => targetKey(l.target)));
  const options = laneTargets(track, devices, project.tracks).filter((t) => !used.has(targetKey(t.target)));
  return (
    <div className="pl-track pl-auto pl-auto-add" style={{ height, paddingLeft: depth * INDENT + 14 }} data-testid="automation-add" data-hint={LANE_HINT}>
      <span className="pl-auto-bar" style={{ background: track.color }} />
      <Select<string>
        label={`Automate on ${track.name}`}
        value=""
        disabled={!options.length}
        width={150}
        options={[
          { value: "", label: options.length ? "+ Automate…" : "Everything is automated" },
          ...options.map((o) => ({ value: targetKey(o.target), label: o.short, group: o.group })),
        ]}
        onChange={(key) => {
          const t = options.find((o) => targetKey(o.target) === key);
          if (t) void run({ type: "add_automation_lane", target: t.target, points: [] });
        }}
      />
    </div>
  );
}
