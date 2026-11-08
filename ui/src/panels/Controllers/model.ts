// The Controllers tab's pure helpers: the script picker's choices, a script's controls in
// brief, and the recent messages of one port.

import type { ControllerScriptChoice, ControllerStatus, MidiInEvent, ProfileSummary, SurfaceView } from "../../api/types";
import type { SelectOption } from "../../components";

/** The picker's value for "no script, plain MIDI" (a script id can't be empty). */
export const NONE = "";
/** The picker's value for "detect the script by the port's name". */
export const AUTO = "auto";

/** What the script picker shows for a controller: detected, a script picked by hand, or none. */
export function scriptValue(c: ControllerStatus): string {
  if (!c.assigned) return AUTO;
  return c.script ?? NONE;
}

/** The `assign` body's `script` for a picker value. */
export function scriptChoice(value: string): ControllerScriptChoice {
  return value === NONE ? null : value;
}

/** The picker's options: auto-detect (naming what it found), each script, then none. */
export function scriptOptions(scripts: readonly ProfileSummary[], c: ControllerStatus): SelectOption<string>[] {
  const detected = !c.assigned ? scripts.find((s) => s.id === c.script) : undefined;
  const auto = !c.assigned ? (detected ? `Auto-detect: ${scriptLabel(detected)}` : "Auto-detect: none found") : "Auto-detect";
  return [
    { value: AUTO, label: auto },
    ...scripts.map((s) => ({ value: s.id, label: scriptLabel(s) })),
    { value: NONE, label: "None (plain MIDI)" },
  ];
}

export function scriptLabel(s: ProfileSummary): string {
  return s.vendor && !s.name.startsWith(s.vendor) ? `${s.vendor} ${s.name}` : s.name;
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** A script's controls in brief: "8 knobs · 9 faders · 16 pads · 6 buttons". */
export function controlCounts(s: ProfileSummary): string {
  const parts = [plural(s.knobs, "knob"), plural(s.faders, "fader"), plural(s.pads, "pad"), plural(s.buttons.length, "button")];
  return parts.filter((p) => !p.startsWith("0 ")).join(" · ") || "no mapped controls";
}

/** Readable button names: "track_next" → "track next". */
export function buttonNames(s: ProfileSummary): string {
  return s.buttons.map((b) => b.replace(/_/g, " ")).join(", ");
}

/**
 * The newest `n` messages from `port`, newest first. Messages without a port (an older studio)
 * count for every port.
 */
export function recentFor<E extends MidiInEvent>(recent: readonly E[], port: string, n: number): E[] {
  const out: E[] = [];
  for (let i = recent.length - 1; i >= 0 && out.length < n; i--) {
    const e = recent[i];
    if (e.port === undefined || e.port === port) out.push(e);
  }
  return out;
}

/** What the knobs work: "Poly · page 2/3", or the track pans without a focused device. */
export function knobsTitle(v: SurfaceView): string {
  if (v.device === null) return "Track pans (no device focused)";
  return v.pages > 1 ? `${v.device} · page ${v.page + 1}/${v.pages}` : v.device;
}
