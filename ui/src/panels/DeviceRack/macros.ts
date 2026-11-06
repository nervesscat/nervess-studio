import type { AdjectiveId, AdjectiveInfo, ParamChange, ParamInfo } from "../../api/types";
import { formatValue } from "../../components";

/** The words in the strip, in order, with short labels that fit a card. */
export const MACROS: readonly { id: AdjectiveId; short: string }[] = [
  { id: "brighter", short: "Bright" },
  { id: "darker", short: "Dark" },
  { id: "warmer", short: "Warm" },
  { id: "punchier", short: "Punch" },
  { id: "wider", short: "Wide" },
  { id: "more_space", short: "Space" },
  { id: "dirtier", short: "Dirt" },
  { id: "softer", short: "Soft" },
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
      const choices = params.find((p) => p.id === c.param)?.choices ?? [];
      return `${c.name} ${formatValue(c.from, c.unit, choices)} → ${formatValue(c.to, c.unit, choices)}`;
    })
    .join(", ");
}

/** The tooltip of a macro button. */
export function macroTitle(info: AdjectiveInfo | undefined, available: boolean): string {
  const what = info ? `${info.label}: ${info.description}` : "";
  const how = available ? "Click: a step · Shift: a nudge · Alt: the other way" : "Nothing on this device answers to it";
  return what ? `${what}\n${how}` : how;
}
