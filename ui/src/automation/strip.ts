// What the automation strip under the playlist shows, kept apart from it so that a knob's menu
// can open a lane there ("Automate").

import { create } from "zustand";
import type { AutomationTarget, Id, Project } from "../api/types";
import { useStudio } from "../store";
import { targetKey } from "./model";

const OPEN_KEY = "nervess.playlist.automation";

function savedOpen(): boolean {
  try {
    return localStorage.getItem(OPEN_KEY) !== "0";
  } catch {
    return true;
  }
}

interface Strip {
  open: boolean;
  /** The master's lanes, though a track is selected. */
  master: boolean;
  /** Targets picked but not drawn yet, per track (or "master"). */
  pending: Record<string, string[]>;
  /** A lane just asked for, to be scrolled into sight. */
  reveal: string | null;
}

export const useStrip = create<Strip>(() => ({ open: savedOpen(), master: false, pending: {}, reveal: null }));

export function setStripOpen(open: boolean) {
  useStrip.setState({ open });
  try {
    localStorage.setItem(OPEN_KEY, open ? "1" : "0");
  } catch {
    // storage unavailable: the choice lasts until reload
  }
}

export const addPending = (scope: string, key: string) =>
  useStrip.setState(({ pending }) => ({ pending: { ...pending, [scope]: [...(pending[scope] ?? []).filter((k) => k !== key), key] } }));

export const dropPending = (scope: string, key: string) =>
  useStrip.setState(({ pending }) => ({ pending: { ...pending, [scope]: (pending[scope] ?? []).filter((k) => k !== key) } }));

/** The track a target belongs to; null is the master, undefined when it is gone. */
export function trackOfTarget(p: Project, t: AutomationTarget): Id | null | undefined {
  if (t.type === "master_volume") return null;
  if (t.type !== "device_param") return p.tracks.find((x) => x.id === t.track)?.id;
  if (p.master.effects.some((d) => d.id === t.device)) return null;
  return p.tracks.find((x) => x.instrument?.id === t.device || x.bus.effects.some((d) => d.id === t.device))?.id;
}

/** Opens the strip on a target's lane: the one it has, or an empty one to draw in. */
export function showLane(target: AutomationTarget) {
  const { project, select } = useStudio.getState();
  const track = project ? trackOfTarget(project, target) : undefined;
  if (track === undefined) return;
  if (track !== null) select({ selectedTrack: track });
  useStrip.setState({ master: track === null });
  addPending(track === null ? "master" : String(track), targetKey(target));
  setStripOpen(true);
  useStrip.setState({ reveal: targetKey(target) });
}
