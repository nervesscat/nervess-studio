import { useRef } from "react";
import type { Device, DeviceInfo, ParamInfo } from "../../api/types";
import { ParamControl } from "../../components";
import { addSample, isLive, paramLaneTarget, useAutomatedValue, useAutomationWrite, writable, writeCommand, type Sample } from "../../automation/live";
import { laneOf } from "../../automation/model";
import { currentBeat, useStudio } from "../../store";
import { paramValue } from "./helpers";

export interface AutoParamProps {
  device: Device;
  info: DeviceInfo;
  param: ParamInfo;
  size?: number;
  /** Where the human usually leaves it (a tick on the knob; U jumps there). */
  usual?: number;
}

/**
 * A device param in the rack, aware of its automation lane: while the transport plays, a live
 * lane moves the control; with "write" armed, a move during playback is recorded into the lane
 * (one command on release) instead of setting the device's own value.
 */
export function AutoParam({ device, info, param: p, size, usual }: AutoParamProps) {
  const run = useStudio((s) => s.run);
  const lane = useStudio((s) => (s.project ? laneOf(s.project, { type: "device_param", device: device.id, param: p.id }) : null));
  const armed = useAutomationWrite((s) => s.armed);
  const base = paramValue(device, p);
  const shown = useAutomatedValue(lane, base);
  const take = useRef<Sample[] | null>(null);

  const recording = () => armed && writable(p) && useStudio.getState().transport.playing;
  const sample = (value: number) => {
    if (!recording()) return;
    take.current = addSample(take.current ?? [], { beat: currentBeat(), value });
  };
  const commit = (value: number) => {
    sample(value);
    const samples = take.current;
    take.current = null;
    const project = useStudio.getState().project;
    const cmd = samples && project ? writeCommand(project, paramLaneTarget(device, info, p), samples) : null;
    void run(cmd ?? { type: "set_param", device: device.id, param: p.id, value });
  };

  const automated = isLive(lane);
  const title = lane
    ? `${p.name}: ${lane.enabled ? "automated" : "automation off"} (${lane.points.length} point${lane.points.length === 1 ? "" : "s"})` +
      (lane.enabled ? ". Follows its lane while playing; stopped, it shows and sets the device's own value." : "") +
      (armed && writable(p) ? " Write is armed: moves during playback are recorded into the lane." : "")
    : armed && writable(p)
      ? `${p.name}: write is armed, a move during playback records a lane`
      : undefined;

  return <ParamControl param={p} value={shown} size={size} automated={automated} title={title} usual={usual} onChange={sample} onCommit={commit} />;
}
