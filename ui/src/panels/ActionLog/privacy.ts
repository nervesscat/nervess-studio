// The human's privacy controls for the action log: which span "Forget…" covers, and the
// question asked before it deletes anything.

import type { ForgetPreview, ForgetRange } from "../../api/types";

export type ForgetPreset = "15m" | "1h" | "today" | "all" | "marked";

export const FORGET_PRESETS: { value: ForgetPreset; label: string }[] = [
  { value: "15m", label: "Last 15 minutes" },
  { value: "1h", label: "Last hour" },
  { value: "today", label: "Today" },
  { value: "all", label: "Everything" },
  { value: "marked", label: "Between marked entries" },
];

const MINUTE = 60_000;

/**
 * The span (Unix ms, inclusive) a preset covers at `now`. `until_ms` is pinned to `now` so the
 * confirmed forget deletes exactly what the preview counted, not what was logged since.
 * "today" starts at local midnight; "marked" spans the given entry times,
 * oldest to newest (null with none).
 */
export function forgetRange(preset: ForgetPreset, now: number, marked: readonly number[] = []): ForgetRange | null {
  switch (preset) {
    case "15m":
      return { since_ms: Math.max(0, now - 15 * MINUTE), until_ms: now };
    case "1h":
      return { since_ms: Math.max(0, now - 60 * MINUTE), until_ms: now };
    case "today": {
      const d = new Date(now);
      d.setHours(0, 0, 0, 0);
      return { since_ms: d.getTime(), until_ms: now };
    }
    case "all":
      return { since_ms: 0, until_ms: now };
    case "marked": {
      if (!marked.length) return null;
      return { since_ms: Math.min(...marked), until_ms: Math.max(...marked) };
    }
  }
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const ACTION_NAMES: Record<string, [string, string]> = {
  command: ["command", "commands"],
  event: ["event", "events"],
  undo: ["undo", "undos"],
  redo: ["redo", "redos"],
  rejected: ["rejected command", "rejected commands"],
};

/** "Forget 12 actions (9 commands, 3 events)? This cannot be undone." */
export function forgetQuestion(p: ForgetPreview): string {
  if (!p.entries) return "Nothing in this range to forget.";
  const parts = Object.entries(p.by_action ?? {})
    .filter(([, n]) => n > 0)
    .sort(([a], [b]) => order(a) - order(b))
    .map(([k, n]) => {
      const [one, many] = ACTION_NAMES[k] ?? [k, k];
      return plural(n, one, many);
    });
  return `Forget ${plural(p.entries, "action")}${parts.length ? ` (${parts.join(", ")})` : ""}? This cannot be undone.`;
}

const order = (k: string) => {
  const i = Object.keys(ACTION_NAMES).indexOf(k);
  return i < 0 ? 99 : i;
};
