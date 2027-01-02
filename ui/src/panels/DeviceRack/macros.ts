import { paramName } from "../../lib/paramName";
import type { AdjectiveId, AdjectiveInfo, AdjectiveResult, Id, ParamChange, ParamInfo } from "../../api/types";
import { formatValue } from "../../components";

/** The words in the strip, in order, with short labels that fit a card and what a click does to the sound. */
export const MACROS: readonly { id: AdjectiveId; short: string; long: string }[] = [
  { id: "brighter", short: "Bright", long: "Brighter" },
  { id: "darker", short: "Dark", long: "Darker" },
  { id: "warmer", short: "Warm", long: "Warmer" },
  { id: "punchier", short: "Punch", long: "Punchier" },
  { id: "wider", short: "Wide", long: "Wider" },
  { id: "more_space", short: "Space", long: "More space" },
  { id: "dirtier", short: "Dirt", long: "Dirtier" },
  { id: "softer", short: "Soft", long: "Softer" },
];

/** Click is one step; shift a nudge (half); alt the other way. */
export function macroAmount(e: { shiftKey: boolean; altKey: boolean }): number {
  const a = e.shiftKey ? 0.5 : 1;
  return e.altKey ? -a : a;
}

/** What a macro did, for its status line: "Cutoff 2.00 kHz → 3.20 kHz, Resonance 20% → 25%". */
export function describeChanges(changes: ParamChange[], params: readonly ParamInfo[] = []): string {
  if (!changes.length) return "nothing to move";
  return changes
    .map((c) => {
      const info = params.find((p) => p.id === c.param);
      const choices = info?.choices ?? [];
      return `${info ? paramName(info, params) : c.name} ${formatValue(c.from, c.unit, choices)} → ${formatValue(c.to, c.unit, choices)}`;
    })
    .join(", ");
}

/** The tooltip of a macro button. */
export function macroTitle(info: AdjectiveInfo | undefined, available: boolean): string {
  const left = info?.steps_left;
  const room = available && left !== undefined ? (left >= 8 ? "" : ` (${left} more step${left === 1 ? "" : "s"})`) : "";
  const at = available && info?.position !== undefined ? `\nNow at ${Math.round(info.position * 100)}% of its range` : "";
  const what = info ? `${info.label}: ${info.description}${room}` : "";
  const how = available ? "Click: a step · Shift: a nudge · Alt: the other way · Drag up/down: choose how much · Ctrl-click: set it where you click (left 0%, right 100%)" : "Nothing on this device answers to it";
  return what ? `${what}${at}\n${how}` : how;
}

/** A chain-wide result in one line: "Cutoff 2.00 kHz → 3.20 kHz, Mix 30% → 38% (2 devices)". */
export function summarizeResult(r: AdjectiveResult, paramsOf: (device: Id) => readonly ParamInfo[] = () => []): string {
  const sends = (r.sends ?? []).map((s) => `Send to ${s.to} ${fmtDb(s.from_db)} → ${fmtDb(s.to_db)} dB`).join(", ");
  if (!r.changes.length) return sends || "Nothing in this chain answers to that; add a device that does";
  const limit = r.devices.some((d) => d.at_limit.length) ? " · at the end of its range" : "";
  const n = r.devices.length;
  const what = n ? r.devices.filter((d) => d.changes.length).map((d) => describeChanges(d.changes, paramsOf(d.device))).join(", ") : describeChanges(r.changes);
  return `${what}${n > 1 ? ` (${n} devices)` : ""}${sends ? `, ${sends}` : ""}${limit}`;
}

/** Pixels of vertical drag per step. */
export const DRAG_PX_PER_STEP = 40;

/** A vertical drag (up is positive) as an amount: quarter steps, -3..3. */
export function dragAmount(dyUp: number): number {
  const steps = Math.round((dyUp / DRAG_PX_PER_STEP) * 4) / 4;
  return Math.max(-3, Math.min(3, steps)) || 0;
}

/** "+1.25" / "−0.5": a drag's amount as the button shows it. */
export function formatAmount(a: number): string {
  return `${a > 0 ? "+" : a < 0 ? "−" : "±"}${Math.abs(a)}`;
}

/** The words for each end of an axis, as studio_semantic::describe names them. */
const ENDS: Partial<Record<AdjectiveId, [string, string]>> = {
  brighter: ["bright", "dark"],
  warmer: ["warm", "thin"],
  punchier: ["punchy", "soft"],
  wider: ["wide", "narrow"],
  more_space: ["spacious", "dry"],
  dirtier: ["dirty", "clean"],
};

/** "bright · dry": the ends of the macro axes a device sits near, from the strip's positions. */
export function soundWords(adjectives: readonly AdjectiveInfo[]): string[] {
  const out: string[] = [];
  for (const a of adjectives) {
    const ends = ENDS[a.id];
    if (!ends || a.position === undefined || a.available === false) continue;
    if (a.position >= 0.7) out.push(ends[0]);
    else if (a.position <= 0.3) out.push(ends[1]);
  }
  return out;
}

/** Where along a button a click landed, 0..1 (snapped to 5%): the position Ctrl-click sets. */
export function clickPosition(clientX: number, left: number, width: number): number {
  if (width <= 0) return 0;
  const t = Math.max(0, Math.min(1, (clientX - left) / width));
  return Math.round(t * 20) / 20;
}

function fmtDb(db: number): string {
  return (Math.round(db * 10) / 10).toString().replace("-", "−");
}
