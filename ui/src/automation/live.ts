// Automation as the rack's knobs see it: the value a lane plays at the playhead (shown live while
// the transport runs), and "write" mode, where a knob moved during playback records its move
// into the lane as one command instead of setting the device's own value.

import { useEffect, useState } from "react";
import { create } from "zustand";
import type { AutomationLane, AutomationTarget, Beats, Command, Device, DeviceInfo, ParamInfo, Project } from "../api/types";
import { formatValue, fromNorm, onFrame, parseValue, toNorm } from "../components";
import { currentBeat, useStudio } from "../store";
import { laneOf, targetKey, valueAt, writePoints, type LaneTarget } from "./model";

/** Whether a lane drives its target during playback (enabled, with points). */
export const isLive = (lane: AutomationLane | null | undefined): lane is AutomationLane => !!lane && lane.enabled && lane.points.length > 0;

/** What the engine plays for a target: the lane's value at `beat` when playing, else `base`. */
export function liveValue(lane: AutomationLane | null | undefined, beat: Beats, base: number, playing: boolean): number {
  return playing && isLive(lane) ? valueAt(lane.points, beat, base) : base;
}

/**
 * The value to show for a control: `base` (the device's own value), or, while the transport
 * plays and the lane is live, the lane's value at the playhead, updated every animation frame.
 * Without a live lane it subscribes to nothing, so only automated controls re-render.
 */
export function useAutomatedValue(lane: AutomationLane | null, base: number): number {
  const playing = useStudio((s) => s.transport.playing);
  const live = playing && isLive(lane);
  const [value, setValue] = useState<number | null>(null);
  useEffect(() => {
    if (!live || !lane) {
      setValue(null);
      return;
    }
    let last = NaN;
    const tick = () => {
      const v = valueAt(lane.points, currentBeat(), base);
      if (v !== last) {
        last = v;
        setValue(v);
      }
    };
    tick();
    return onFrame(tick);
  }, [live, lane, base]);
  return live && value !== null ? value : base;
}

/** A device param as a lane target (the same shape the automation lanes use). */
export function paramLaneTarget(device: Device, info: DeviceInfo, p: ParamInfo): LaneTarget {
  const target: AutomationTarget = { type: "device_param", device: device.id, param: p.id };
  return {
    key: targetKey(target),
    label: `${device.name || info.name}: ${p.group ? `${p.group} ` : ""}${p.name}`,
    group: device.name || info.name,
    short: `${p.group ? `${p.group} ` : ""}${p.name}`,
    target,
    toNorm: (v) => toNorm(v, p),
    fromNorm: (n) => fromNorm(n, p),
    format: (v) => formatValue(v, p.unit, p.choices),
    parse: (text, shown) => parseValue(text, p, shown),
    current: device.params[p.id] ?? p.default,
  };
}

/** Params that can be written by a drag (switches and menus are set, not recorded). */
export const writable = (p: ParamInfo): boolean => p.unit !== "toggle" && p.unit !== "choice";

export interface Sample {
  beat: Beats;
  value: number;
}

/**
 * A sample appended to a recording. The playhead only moves forward while one gesture records,
 * so a sample behind the last (the loop wrapped) ends the take: later samples are dropped
 * rather than drawn back over the start of the loop. A sample at the same beat replaces the last.
 */
export function addSample(samples: readonly Sample[], s: Sample): Sample[] {
  const last = samples[samples.length - 1];
  if (!last) return [s];
  if (s.beat < last.beat - 1e-9) return samples as Sample[];
  if (s.beat - last.beat < 1e-6) return [...samples.slice(0, -1), s];
  return [...samples, s];
}

/** The command a finished take sends: its samples, thinned, written into the target's lane. */
export function writeCommand(project: Project, target: LaneTarget, samples: readonly Sample[]): Command | null {
  return writePoints(laneOf(project, target.target), target, samples);
}

/** Whether "write" is armed (rack-wide, not saved). */
export const useAutomationWrite = create<{ armed: boolean; setArmed: (armed: boolean) => void }>((set) => ({
  armed: false,
  setArmed: (armed) => set({ armed }),
}));
