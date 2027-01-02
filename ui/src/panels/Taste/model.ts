// The Taste panel's data: GET /api/taste's brief and corrections (studio_log::brief::Brief,
// studio_log::corrections::Corrections), the explain route (brief::Explanation) and the
// correction requests (corrections::Change). Mirrors the Rust types.
import { plainError, request as fetch } from "../../lib/errors";
import type { DeviceInfo, ParamInfo } from "../../api/types";
import { decimalPoint, formatValue, parseValue } from "../../components/scale";
import { paramName } from "../../lib/paramName";

export type Confidence = "low" | "medium" | "high";

export interface Fact {
  key: string;
  value: number | string;
  text: string;
  evidence: number;
  confidence: Confidence;
  pinned?: boolean;
}

export interface Brief {
  learnt_from: number;
  facts: Fact[];
}

export interface Pin {
  key: string;
  value: number | string;
  note?: string;
  at_ms: number;
}

export interface Corrections {
  reset_at_ms?: number;
  pins: Pin[];
  forgotten: { key: string; at_ms: number }[];
  genres: Record<string, string>;
}

export interface Scope {
  projects?: string[];
  since_ms?: number;
}

export interface TasteBrief {
  brief: Brief;
  corrections: Corrections;
  scope: Scope;
  /** Every project's genre: the human's tags over the ones read from the log (templates). */
  genres?: Record<string, string>;
}

export interface Explanation {
  key: string;
  fact: Fact | null;
  forgotten: boolean;
  learnt: Fact | null;
  because: string[];
  query: unknown;
}

export type Change =
  | { action: "pin"; key: string; value: number | string; note?: string }
  | { action: "forget"; key: string }
  | { action: "unset"; key: string }
  | { action: "reset" }
  | { action: "tag_genre"; project?: string; genre: string };

/** What the profile learns from: everything, the open project, or a genre's projects. */
export type ScopeChoice = { kind: "all" } | { kind: "project"; project: string } | { kind: "genre"; genre: string };

export function scopeQuery(s: ScopeChoice): string {
  if (s.kind === "project") return `project=${encodeURIComponent(s.project)}`;
  if (s.kind === "genre") return `genre=${encodeURIComponent(s.genre)}`;
  return "";
}

async function json<T>(r: Response): Promise<T> {
  const body = (await r.json().catch(() => null)) as (T & { error?: string }) | null;
  if (!r.ok) throw new Error(plainError(body?.error ?? "The taste profile could not be read."));
  return body as T;
}

export async function fetchBrief(scope: ScopeChoice): Promise<TasteBrief> {
  const q = scopeQuery(scope);
  return json<TasteBrief>(await fetch(`/api/taste?edits=0${q ? `&${q}` : ""}`));
}

export async function explain(key: string, scope: ScopeChoice): Promise<Explanation> {
  const q = scopeQuery(scope);
  return json<Explanation>(await fetch(`/api/taste/explain?key=${encodeURIComponent(key)}${q ? `&${q}` : ""}`));
}

export async function correct(change: Change): Promise<{ corrections: Corrections }> {
  return json(await fetch("/api/taste/correct", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(change) }));
}

export async function deleteAll(confirm: boolean): Promise<{ preview?: boolean; entries?: number; deleted?: { entries: number } }> {
  return json(await fetch("/api/taste/delete", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ confirm }) }));
}

export const EXPORT_URL = "/api/taste/export";

/** The groups the panel shows facts in, by key prefix, in this order. */
export const GROUPS: { id: string; label: string; match: (key: string) => boolean }[] = [
  { id: "project", label: "Project", match: (k) => ["tempo", "time_signature", "key", "scale"].includes(k) },
  { id: "mix", label: "Mix", match: (k) => k.startsWith("mix:") },
  { id: "sounds", label: "Sounds", match: (k) => /^(device|param|preset):/.test(k) },
  { id: "roles", label: "Parts", match: (k) => k.startsWith("role:") },
  { id: "agents", label: "Agents", match: (k) => k.startsWith("agent:") || k.startsWith("adjust:") },
  { id: "said", label: "What you said", match: (k) => k.startsWith("said:") },
];

/** Facts by group, in the brief's order within each; empty groups left out; unknown keys last. */
export function grouped(facts: readonly Fact[]): { id: string; label: string; facts: Fact[] }[] {
  const out = GROUPS.map((g) => ({ id: g.id, label: g.label, facts: facts.filter((f) => g.match(f.key)) }));
  const other = facts.filter((f) => !GROUPS.some((g) => g.match(f.key)));
  out.push({ id: "other", label: "Other", facts: other });
  return out.filter((g) => g.facts.length > 0);
}

const MIX_LABELS: Record<string, string> = {
  level: "Track level",
  width: "Stereo width",
  effects: "Effects per track",
  chain: "Track chain",
  master_level: "Master level",
  master_chain: "Master chain",
  reverb: "Reverb amount",
};

/** A fact's words with its devices by name: "fx.eq > fx.delay" reads "Parametric EQ → Delay". */
export function withNames(text: string, names: ReadonlyMap<string, string>): string {
  return text.replace(/\b(?:synth|fx)\.[\w-]+/g, (k) => names.get(k) ?? k).replace(/ > /g, " → ");
}

/** The parameter a fact is about ("param:synth.mono/cutoff", also under "adjust:"), if the studio has it. */
export function factParam(key: string, devices: readonly DeviceInfo[]): { param: ParamInfo; name: string } | null {
  const m = /^(?:adjust:)?param:([^/]+)\/(.+)$/.exec(key);
  const params = m ? devices.find((d) => d.kind === m[1])?.params : undefined;
  const param = params?.find((p) => p.id === m![2]);
  return param ? { param, name: paramName(param, params!) } : null;
}

/** A fact's words, a parameter's numbers written as its knob shows them: "1200 (800–2000), turned 3×" → "1.20 kHz (…)". */
export function factText(f: Pick<Fact, "key" | "text">, names: ReadonlyMap<string, string>, devices: readonly DeviceInfo[]): string {
  const text = withNames(f.text, names);
  const of = factParam(f.key, devices);
  if (!of) return text;
  // What follows is counted, not set: "turned 3×", "(3×)".
  const end = text.search(/, turned| \(\d+×\)/);
  const [values, rest] = end < 0 ? [text, ""] : [text.slice(0, end), text.slice(end)];
  return values.replace(/-?\d+(?:\.\d+)?/g, (n) => formatValue(Number(n), of.param.unit, of.param.choices)) + rest;
}

/** A fact's key as a label: "param:synth.mono/cutoff" → "Mono › Cutoff". */
export function keyLabel(key: string, names: ReadonlyMap<string, string> = new Map(), devices: readonly DeviceInfo[] = []): string {
  const [area, rest = ""] = key.includes(":") ? [key.slice(0, key.indexOf(":")), key.slice(key.indexOf(":") + 1)] : [key, ""];
  const kind = (k: string) => names.get(k) ?? k;
  switch (area) {
    case "tempo":
      return "Tempo";
    case "time_signature":
      return "Time signature";
    case "key":
      return "Key";
    case "scale":
      return "Scale";
    case "mix":
      return MIX_LABELS[rest] ?? rest;
    case "device":
      return kind(rest);
    case "param":
    case "preset": {
      const i = rest.indexOf("/");
      return i < 0 ? rest : `${kind(rest.slice(0, i))} › ${factParam(key, devices)?.name ?? rest.slice(i + 1)}`;
    }
    case "role":
      return rest.charAt(0).toUpperCase() + rest.slice(1);
    case "agent":
      return rest;
    case "said":
      return `#${rest}`;
    case "adjust":
      // How the human edits agents' values: "adjust:param:fx.delay/mix" → "Agents' Delay › mix".
      return `Agents' ${keyLabel(rest, names, devices).replace(/^Track level$/, "levels").replace(/^Stereo width$/, "panning")}`;
    default:
      return key;
  }
}

/** What the human types to pin a value: a number stays a number, anything else is a word. */
export function parsePinValue(text: string): number | string | null {
  const t = text.trim();
  if (!t) return null;
  const n = Number(t);
  return Number.isFinite(n) && /^[-+]?(\d+\.?\d*|\.\d+)$/.test(t) ? n : t;
}

/**
 * What is typed to pin a fact whose learnt value is `learnt`. Where that is a number, so must the pin
 * be (agents read it as one); a unit after it is understood ("120 bpm", "-6 dB"). Null: nothing typed.
 */
export function pinFor(learnt: unknown, text: string, param?: ParamInfo): { value: number | string } | { error: string } | null {
  const t = text.trim();
  if (!t) return null;
  if (param && typeof learnt === "number") {
    const v = parseValue(t, param, learnt);
    return v === null ? { error: `Type a value, such as ${formatValue(learnt, param.unit, param.choices)}` } : { value: v };
  }
  if (typeof learnt !== "number") return { value: parsePinValue(t)! };
  const m = /^([-+−]?(?:\d+\.?\d*|\.\d+))\s*(?:bpm|dB|%)?$/i.exec(decimalPoint(t));
  return m ? { value: Number(m[1].replace("−", "-")) } : { error: `Type a number, such as ${learnt}` };
}

/** Whether a fact can be pinned to a new value (what was said is the human's own already). */
export const pinnable = (key: string) => !key.startsWith("said:") && !key.startsWith("agent:");

export const CONF_LABEL: Record<Confidence, string> = { low: "low", medium: "med", high: "high" };

/** Genres in use, sorted, each once. */
export function genres(c: Corrections | undefined, all?: Record<string, string>): string[] {
  return [...new Set(Object.values(all ?? c?.genres ?? {}))].filter((g) => g !== "").sort();
}
