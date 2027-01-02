// The sample browser's pure logic: views, keys, tempo/key sync of previews, formatting.

import type { BrowserEntry, BrowserQuery } from "../../api/types";

/** What the list shows: a place (all of it or one folder), favourites, or recent files. */
export type View =
  | { kind: "place"; place: string; folder?: string }
  | { kind: "favourites" }
  | { kind: "recent" }
  | { kind: "similar"; path: string; name: string };

export const NOTE_NAMES = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"] as const;

/** Pitch class and minor-ness of "Am", "F#", "Eb minor", "C maj"; null if not a key. */
export function parseKey(s: string | undefined | null): { pc: number; minor: boolean } | null {
  if (!s) return null;
  const m = /^\s*([A-Ga-g])([#b]?)\s*(m|min|minor|maj|major)?\s*$/.exec(s);
  if (!m) return null;
  const base = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 }[m[1].toUpperCase() as "C"]!;
  const acc = m[2] === "#" ? 1 : m[2] === "b" ? -1 : 0;
  const minor = m[3] === "m" || m[3] === "min" || m[3] === "minor";
  return { pc: (base + acc + 12) % 12, minor };
}

export const keyName = (pc: number, minor: boolean) => `${NOTE_NAMES[((pc % 12) + 12) % 12]}${minor ? "m" : ""}`;

/** Every key, majors then minors, for a picker. */
export const ALL_KEYS = [...NOTE_NAMES.map((_, i) => keyName(i, false)), ...NOTE_NAMES.map((_, i) => keyName(i, true))];

/**
 * Semitones (-6..+5) that move a sample in key `from` to key `to`, comparing tonics of the
 * same mode, or a minor key with its relative major (Am fits C with no shift). null when either
 * is unknown.
 */
export function keyShift(from: string | undefined, to: string | undefined): number | null {
  const a = parseKey(from);
  const b = parseKey(to);
  if (!a || !b) return null;
  // Compare as majors: a minor key's relative major is 3 semitones up.
  const ma = a.minor ? a.pc + 3 : a.pc;
  const mb = b.minor ? b.pc + 3 : b.pc;
  let d = (((mb - ma) % 12) + 12) % 12;
  if (d > 5) d -= 12;
  return d;
}

/** How a preview plays against the project. */
export interface PreviewPlan {
  /** Media playback rate. */
  rate: number;
  /** Keep the pitch while changing speed (time-stretch) or let it follow (repitch). */
  preservePitch: boolean;
  /** What the sync did, for the status line. */
  label: string;
  loop: boolean;
}

/**
 * Tempo sync stretches a loop with a known tempo to the project tempo (pitch kept), at half or
 * double time when that is closer; key sync repitches a sample with a known key to `projectKey`
 * when tempo is not being synced (one browser preview cannot do both independently).
 */
export function previewPlan(e: Pick<BrowserEntry, "bpm" | "key" | "loop">, projectBpm: number, opts: { tempo: boolean; key: boolean; projectKey?: string }): PreviewPlan {
  if (opts.tempo && e.loop && e.bpm && e.bpm > 0 && projectBpm > 0) {
    let rate = projectBpm / e.bpm;
    // Prefer the multiple closest to 1 (a 70 BPM loop at 140 plays at its own speed).
    for (const m of [2, 0.5]) if (Math.abs(Math.log2(rate * m)) < Math.abs(Math.log2(rate))) rate *= m;
    rate = Math.min(4, Math.max(0.25, rate));
    const same = Math.abs(rate - 1) < 0.001;
    return { rate, preservePitch: true, loop: true, label: same ? `${fmtBpm(e.bpm)} BPM` : `${fmtBpm(e.bpm)} → ${fmtBpm(e.bpm * rate)} BPM` };
  }
  const shift = opts.key ? keyShift(e.key, opts.projectKey) : null;
  if (shift) {
    return { rate: Math.pow(2, shift / 12), preservePitch: false, loop: e.loop, label: `${e.key} → ${opts.projectKey} (${shift > 0 ? "+" : ""}${shift} st)` };
  }
  return { rate: 1, preservePitch: true, loop: e.loop, label: "" };
}

export const fmtBpm = (b: number) => (Math.abs(b - Math.round(b)) < 0.05 ? String(Math.round(b)) : b.toFixed(1));

/** Seconds as 0.42s, 3.8s or 1:05. */
export function fmtSeconds(s: number): string {
  if (s < 1) return `${s.toFixed(2)}s`;
  if (s < 60) return `${s.toFixed(1)}s`;
  const m = Math.floor(s / 60);
  return `${m}:${String(Math.floor(s - m * 60)).padStart(2, "0")}`;
}

/** The search for a view, text and filters. */
export function queryFor(view: View, text: string, filters: { tags: string[]; loops?: boolean; key?: string; bpm?: [number, number] | null; sort?: BrowserQuery["sort"] }): BrowserQuery {
  const q: BrowserQuery = { text, tags: filters.tags, loops: filters.loops, key: filters.key, sort: filters.sort, limit: 500 };
  if (filters.bpm) [q.bpm_min, q.bpm_max] = filters.bpm;
  if (view.kind === "place") {
    q.place = view.place;
    if (view.folder) q.folder = view.folder;
  }
  if (view.kind === "favourites") q.favourites = true;
  return q;
}

/** Whether the view comes with an order of its own (the closest first, the latest first) and as one list. */
export const hasOwnOrder = (view: View) => view.kind === "similar" || view.kind === "recent";

/**
 * What the search, the filters and a column header leave of such a list. They mean what they mean in
 * a search of the library (studio-library, `index.rs`); without `sort` the list keeps its own order.
 */
export function refine(entries: readonly BrowserEntry[], q: BrowserQuery, sort: BrowserQuery["sort"] | null): BrowserEntry[] {
  const words = (q.text ?? "").toLowerCase().split(/\s+/).filter(Boolean);
  const key = parseKey(q.key);
  const keyRank = (e: BrowserEntry) => {
    const k = parseKey(e.key);
    return k ? k.pc * 2 + (k.minor ? 1 : 0) : 99;
  };
  const left = entries.filter((e) => {
    if (q.loops !== undefined && q.loops !== e.loop) return false;
    if (q.bpm_min !== undefined && !(e.bpm !== undefined && e.bpm >= q.bpm_min)) return false;
    if (q.bpm_max !== undefined && !(e.bpm !== undefined && e.bpm <= q.bpm_max)) return false;
    if (key) {
      const k = parseKey(e.key);
      if (!k || k.pc !== key.pc || k.minor !== key.minor) return false;
    }
    const tags = [...e.tags, ...(e.user_tags ?? [])];
    if (!(q.tags ?? []).every((t) => tags.some((x) => x.toLowerCase() === t.toLowerCase()))) return false;
    const hay = `${e.rel} ${tags.join(" ")} ${e.category} ${e.key ?? ""} ${e.place}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
  if (!sort) return left;
  const by = (f: (e: BrowserEntry) => number) => (a: BrowserEntry, b: BrowserEntry) => f(a) - f(b) || a.name.localeCompare(b.name);
  if (sort === "bpm") return left.sort(by((e) => e.bpm ?? Infinity));
  if (sort === "key") return left.sort(by(keyRank));
  if (sort === "seconds") return left.sort(by((e) => e.seconds));
  return left.sort((a, b) => a.name.localeCompare(b.name));
}

/** The folders directly under `folder` (rel paths of entries), for the folder tree. */
export function subfolders(entries: readonly Pick<BrowserEntry, "rel">[], folder = ""): string[] {
  const prefix = folder ? `${folder.replace(/\/+$/, "")}/` : "";
  const out = new Set<string>();
  for (const e of entries) {
    if (!e.rel.startsWith(prefix)) continue;
    const rest = e.rel.slice(prefix.length);
    const i = rest.indexOf("/");
    if (i > 0) out.add(prefix + rest.slice(0, i));
  }
  return [...out].sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
}

/** "Verse, keeper,, too bright" → ["verse", "keeper", "too bright"]. */
export function splitTags(text: string): string[] {
  const out: string[] = [];
  for (const t of text.split(",")) {
    const v = t.trim().toLowerCase();
    if (v && !out.includes(v)) out.push(v);
  }
  return out;
}

/** Seconds until the next bar line at `beat` (for starting a synced loop on the bar). */
export function secondsToNextBar(beat: number, bpm: number, beatsPerBar: number): number {
  if (bpm <= 0 || beatsPerBar <= 0) return 0;
  const next = Math.ceil(beat / beatsPerBar - 1e-6) * beatsPerBar;
  return Math.max(0, ((next - beat) * 60) / bpm);
}

/** The tempos within 6% of `bpm`, for the "near the project tempo" filter. */
export const tempoRange = (bpm: number): [number, number] => [Math.round(bpm * 0.94 * 10) / 10, Math.round(bpm * 1.06 * 10) / 10];

/** The row a list key moves the cursor to, from row `i` (-1: none) of `n`; null for other keys. `page` rows for PageUp and PageDown. */
export function listStep(key: string, i: number, n: number, page = 10): number | null {
  if (n <= 0) return null;
  const last = n - 1;
  switch (key) {
    case "ArrowDown":
      return Math.min(last, i + 1);
    case "ArrowUp":
      return Math.max(0, i - 1);
    case "Home":
      return 0;
    case "End":
      return last;
    case "PageDown":
      return Math.min(last, Math.max(0, i) + page);
    case "PageUp":
      return Math.max(0, i - page);
    default:
      return null;
  }
}
