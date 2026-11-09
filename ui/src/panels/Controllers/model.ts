// The Controllers tab's pure helpers: the script picker's choices, a script's controls in
// brief, and the recent messages of one port.

import type { ControllerProfile, ControllerScriptChoice, ControllerStatus, MidiInEvent, ProfileSummary, SurfaceView, VelocityCurve } from "../../api/types";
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

/** The velocity picker's value for "the script's curve" (no curve of the port's own). */
export const SCRIPT_CURVE = "script";
/** The fixed velocity a "Fixed" pick starts at. */
export const FIXED_DEFAULT = 100;

export type CurvePick = typeof SCRIPT_CURVE | "linear" | "soft" | "hard" | "fixed";

const CURVE_NAMES: Record<Exclude<CurvePick, typeof SCRIPT_CURVE>, string> = { linear: "Linear", soft: "Soft", hard: "Hard", fixed: "Fixed" };

/** A curve in words: "Soft", "Fixed 100". */
export function curveLabel(c: VelocityCurve): string {
  return typeof c === "string" ? CURVE_NAMES[c] : `Fixed ${c.fixed}`;
}

/** The picker's value for a curve. */
export function curvePick(c: VelocityCurve): CurvePick {
  return typeof c === "string" ? c : "fixed";
}

/** The velocity picker's options; the first names the curve the controller has now. */
export function curveOptions(now: VelocityCurve): SelectOption<CurvePick>[] {
  return [
    { value: SCRIPT_CURVE, label: `Script default (${curveLabel(now)})` },
    ...(["linear", "soft", "hard", "fixed"] as const).map((v) => ({ value: v, label: CURVE_NAMES[v] })),
  ];
}

/** The `velocity` body's `curve` for a pick: null for the script's, a fixed velocity clamped to 1-127. */
export function curveOf(pick: CurvePick, fixed: number = FIXED_DEFAULT): VelocityCurve | null {
  if (pick === SCRIPT_CURVE) return null;
  if (pick === "fixed") return { fixed: clampVelocity(fixed) };
  return pick;
}

export function clampVelocity(v: number): number {
  return Number.isFinite(v) ? Math.max(1, Math.min(127, Math.round(v))) : FIXED_DEFAULT;
}

/** A script as the editor shows it. */
export function scriptText(p: ControllerProfile): string {
  return JSON.stringify(p, null, 2);
}

/**
 * The editor's text as a script to save, or why it isn't one. Only the JSON and the id and name
 * are checked here; the studio checks the rest (and says what is wrong).
 */
export function parseScript(text: string): { script: ControllerProfile } | { error: string } {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch (e) {
    return { error: `Not valid JSON: ${e instanceof Error ? e.message : e}` };
  }
  if (!v || typeof v !== "object" || Array.isArray(v)) return { error: "A script is a JSON object." };
  const p = v as Partial<ControllerProfile>;
  if (typeof p.id !== "string" || !p.id.trim()) return { error: "The script needs an id." };
  if (typeof p.name !== "string" || !p.name.trim()) return { error: "The script needs a name." };
  return { script: p as ControllerProfile };
}
