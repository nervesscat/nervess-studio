import type { AutomationMode, Command, Id, Project } from "../api/types";

/** The automation modes in console order, with what each does (model.rs `AutomationMode`). */
export const MODES: readonly { mode: AutomationMode; label: string; help: string }[] = [
  { mode: "off", label: "Off", help: "Off: the lanes keep their points but do not play; the faders and knobs play as set" },
  { mode: "read", label: "Read", help: "Read: the lanes play" },
  { mode: "touch", label: "Touch", help: "Touch: the lanes play; moving a control records over them until you let go" },
  { mode: "latch", label: "Latch", help: "Latch: the lanes play; moving a control records over them until the transport stops" },
  { mode: "write", label: "Write", help: "Write: playing records every control over its lanes from where playback starts" },
  { mode: "trim", label: "Trim", help: "Trim: the volume lane rides on the fader, so moving the fader lifts or lowers the whole move" },
];

/** A channel's mode: a track's, or the master's (`track` null). Read when unset. */
export function modeOf(project: Project, track: Id | null): AutomationMode {
  if (track === null) return project.master_automation_mode ?? "read";
  return project.tracks.find((t) => t.id === track)?.automation_mode ?? "read";
}

/** Sets a channel's mode (one undoable command). */
export const setMode = (track: Id | null, mode: AutomationMode): Command => ({ type: "set_automation_mode", track, mode });

/** Whether a channel in `mode` records a control's move made while the transport plays. */
export const records = (mode: AutomationMode): boolean => mode === "touch" || mode === "latch" || mode === "write";
