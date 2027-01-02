// GET /api/taste: the taste profile agents read (studio_log::taste::TasteProfile, the fields
// this view shows) and the fate of each recent agent edit (EditFate). Mirrors the Rust types.
import { request as fetch } from "../../lib/errors";

export interface Count {
  name: string;
  count: number;
}

export interface Stats {
  count: number;
  min: number;
  max: number;
  median: number;
  mean: number;
  recent?: number;
}

export type Fate = "kept" | "adjusted" | "reverted" | "undone" | "withdrawn";

export interface Fates {
  steps: number;
  kept: number;
  adjusted: number;
  reverted: number;
  undone: number;
  withdrawn: number;
}

export interface AgentAcceptance extends Fates {
  agent: string;
  acceptance: number;
  survival: number;
  recent_acceptance?: number;
  last_ms?: number;
  by_command: Record<string, Fates>;
}

export interface PresetTaste {
  name: string;
  browsed: number;
  loaded: number;
  kept: number;
  removed: number;
  /** Loaded, then swapped for another preset on the same device. */
  replaced?: number;
}

export interface DeviceTaste {
  kind: string;
  added: number;
  added_by_human: number;
  added_by_agent: number;
  kept: number;
  removed: number;
  undone: number;
  kept_ratio: number;
  recent_kept_ratio?: number;
  last_used_ms?: number;
  params: Record<string, { settled: Stats | null; human_tweaks: number }>;
  presets: PresetTaste[];
}

export interface Key {
  name: string;
  confidence: number;
}

export interface TasteProfile {
  span: {
    entries: number;
    first_ms: number;
    last_ms: number;
    sessions: number;
    projects: number;
    human_actions: number;
    agent_actions: number;
    human_commands: Count[];
    human_events: Count[];
    drift: number;
  };
  devices: DeviceTaste[];
  tempo: Stats | null;
  time_signatures: Count[];
  notes: {
    notes: number;
    lowest: string | null;
    highest: string | null;
    velocity: Stats | null;
    overall_key: Key | null;
  };
  mix: {
    tracks: number;
    track_volume_db: Stats | null;
    panned_share: number;
    chains: Count[];
    master_chains: Count[];
  };
  agents: AgentAcceptance[];
  feedback: { seq: number; at_ms: number; by: string; text: string; about: string | null; sentiment: string | null }[];
}

export interface EditFate {
  seq: number;
  at_ms: number;
  agent: string;
  command_type: string;
  commands: number;
  about: string;
  fate: Fate;
  decided_by: number | null;
}

export interface Taste {
  profile: TasteProfile;
  edits: EditFate[];
}

export async function fetchTaste(edits = 100): Promise<Taste> {
  const r = await fetch(`/api/taste?edits=${edits}`);
  if (!r.ok) throw new Error("The taste profile could not be read.");
  return (await r.json()) as Taste;
}

/** Fates in the order the bars stack them: what stayed first, what the human threw out last. */
export const FATES: { fate: Fate; label: string; title: string }[] = [
  { fate: "kept", label: "kept", title: "Kept as the agent left it" },
  { fate: "adjusted", label: "adjusted", title: "You changed the same value to something else" },
  { fate: "reverted", label: "reverted", title: "You set it back, or removed what it made" },
  { fate: "undone", label: "undone", title: "You undid it" },
  { fate: "withdrawn", label: "withdrawn", title: "The agent undid it itself" },
];

/** Bar segments as fractions of the total, skipping empty ones. */
export function segments(counts: Partial<Record<string, number>>, order: readonly string[]): { key: string; n: number; share: number }[] {
  const total = order.reduce((s, k) => s + (counts[k] ?? 0), 0);
  if (!total) return [];
  return order.filter((k) => (counts[k] ?? 0) > 0).map((k) => ({ key: k, n: counts[k]!, share: counts[k]! / total }));
}

/** "fx.delay" → the device's display name when the studio knows the kind. */
export function kindName(kind: string, names: ReadonlyMap<string, string>): string {
  return names.get(kind) ?? kind;
}

/** Where the human is lately: the recency-weighted median, or the median when the profile has no recent figure. */
export const lately = (s: Stats) => (typeof s.recent === "number" && Number.isFinite(s.recent) ? s.recent : s.median);

export const percent = (x: number) => `${Math.round(Math.max(0, Math.min(1, x)) * 100)}%`;

/** Devices worth showing: most used first (the profile's order), at most `n`. */
export function topDevices(devices: readonly DeviceTaste[], n = 12): DeviceTaste[] {
  return devices.filter((d) => d.added > 0).slice(0, n);
}

/** Verbs of commands whose past is not made with -d or -ed. */
const PAST: Record<string, string> = {
  set: "Set", split: "Split", make: "Made", write: "Wrote", freeze: "Froze", unfreeze: "Unfroze", copy: "Copied", trim: "Trimmed", thin: "Thinned", comp: "Comped",
};
/** Words of command names as the rest of the studio writes them. */
const WORDS: Record<string, string> = { midi: "MIDI", vca: "VCA" };

/**
 * Readable edit: the log's own line for it (`line`), else, for one older than the lines read in, what
 * its first command did: "add_midi_clip" → "Added MIDI clip", "set_param" on "fx.delay" → "Changed
 * settings · Delay". Track numbers are left out: in another song they meant another track.
 */
export function editLine(e: EditFate, names: ReadonlyMap<string, string>, line: string | null = null): string {
  if (line) return line;
  const [verb, ...rest] = e.command_type.replace(/^set_params?$/, "change_settings").split("_");
  const did = PAST[verb] ?? `${verb[0]?.toUpperCase() ?? ""}${verb.slice(1)}${verb.endsWith("e") ? "d" : "ed"}`;
  const device = names.get(e.about);
  const more = e.commands > 1 ? ` + ${e.commands - 1} more` : "";
  return `${[did, ...rest.map((w) => WORDS[w] ?? w)].join(" ")}${device ? ` · ${device}` : ""}${more}`;
}
