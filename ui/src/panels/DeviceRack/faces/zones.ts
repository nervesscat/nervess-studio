// The zone map editor's model: a sampler's `zone.<name>` data ("root lo hi [vel_lo vel_hi]
// [tune=st] [gain=dB] [pan=-1..1] path") and a multisampler's `region.<name>` data (inline SFZ
// opcodes, "sample=/x.wav lokey=36 hikey=48 pitch_keycenter=40 ..."), read into one shape and
// written back as that one data entry. Pure functions; the face sends what they return.

import type { Command, Id } from "../../../api/types";

/** A zone as the map draws and edits it, whichever format it is stored in. */
export interface Zone {
  /** The data key it is stored under ("zone.c3", "region.kick"). */
  key: string;
  lo: number;
  hi: number;
  velLo: number;
  velHi: number;
  root: number;
  /** Semitones (fractions are fine). */
  tune: number;
  /** dB. */
  volume: number;
  /** -1 (left) .. 1 (right). */
  pan: number;
  sample: string;
}

export interface ZoneFormat {
  /** The data key prefix its zones are stored under. */
  prefix: "zone." | "region.";
  parse: (key: string, value: string) => Zone | null;
  /** The entry's new value, keeping what the editor does not know of the old one (SFZ opcodes). */
  format: (z: Zone, old?: string) => string;
}

const clampKey = (n: number) => Math.max(0, Math.min(127, Math.round(n)));
const num = (n: number, digits = 2) => String(Number(n.toFixed(digits)));

// ---- synth.sampler: "root lo hi [vel_lo vel_hi] [tune=] [gain=] [pan=] path" ----

export function parseSamplerZone(key: string, value: string): Zone | null {
  let rest = value.trim();
  const nums: number[] = [];
  while (nums.length < 5) {
    const m = /^(\d+)\s+(?=\S)/.exec(rest);
    if (!m || Number(m[1]) > 127) break;
    nums.push(Number(m[1]));
    rest = rest.slice(m[0].length);
  }
  if (nums.length !== 3 && nums.length !== 5) return null;
  const [root, lo, hi, velLo = 0, velHi = 127] = nums;
  const z: Zone = { key, lo, hi, velLo, velHi, root, tune: 0, volume: 0, pan: 0, sample: "" };
  for (;;) {
    const m = /^(tune|gain|pan)=(-?[\d.]+)\s+(?=\S)/.exec(rest);
    if (!m || !Number.isFinite(Number(m[2]))) break;
    const v = Number(m[2]);
    if (m[1] === "tune") z.tune = v;
    else if (m[1] === "gain") z.volume = v;
    else z.pan = v;
    rest = rest.slice(m[0].length);
  }
  z.sample = rest.trim();
  return z.sample ? z : null;
}

export function formatSamplerZone(z: Zone): string {
  const parts = [z.root, z.lo, z.hi].map(clampKey).map(String);
  if (z.velLo !== 0 || z.velHi !== 127) parts.push(String(clampKey(z.velLo)), String(clampKey(z.velHi)));
  if (z.tune) parts.push(`tune=${num(z.tune)}`);
  if (z.volume) parts.push(`gain=${num(z.volume, 1)}`);
  if (z.pan) parts.push(`pan=${num(z.pan)}`);
  parts.push(z.sample);
  return parts.join(" ");
}

export const SAMPLER_ZONES: ZoneFormat = { prefix: "zone.", parse: parseSamplerZone, format: (z) => formatSamplerZone(z) };

// ---- synth.multisampler: inline SFZ opcodes ----

/**
 * Opcodes in order, as the studio reads them: a value runs to the next `word=`, so `sample`
 * paths may hold spaces; other values are their first word.
 */
export function parseOpcodes(text: string): [string, string][] {
  const out: [string, string][] = [];
  const re = /([A-Za-z0-9_$]+)=/g;
  const starts: { key: string; at: number; end: number }[] = [];
  for (let m = re.exec(text); m; m = re.exec(text)) {
    // A key starts a token: at the beginning or after whitespace.
    if (m.index > 0 && !/\s/.test(text[m.index - 1])) continue;
    starts.push({ key: m[1], at: m.index, end: m.index + m[0].length });
  }
  starts.forEach((s, i) => {
    const raw = text.slice(s.end, starts[i + 1]?.at ?? text.length).trim();
    out.push([s.key, s.key.toLowerCase() === "sample" ? raw : raw.split(/\s+/)[0] ?? ""]);
  });
  return out;
}

export const formatOpcodes = (ops: readonly [string, string][]): string => ops.map(([k, v]) => `${k}=${v}`).join(" ");

/** An opcode's value (the last one wins, as in SFZ). */
export const opcode = (ops: readonly [string, string][], key: string): string | undefined => {
  for (let i = ops.length - 1; i >= 0; i--) if (ops[i][0] === key) return ops[i][1];
  return undefined;
};

/** Sets (or, with `undefined` / "", removes) opcodes in place, appending new ones. */
export function withOpcodes(ops: readonly [string, string][], set: Record<string, string | undefined>): [string, string][] {
  const out: [string, string][] = [];
  const done = new Set<string>();
  for (const [k, v] of ops) {
    if (!(k in set)) out.push([k, v]);
    else if (!done.has(k)) {
      done.add(k);
      const nv = set[k];
      if (nv !== undefined && nv !== "") out.push([k, nv]);
    }
  }
  for (const [k, v] of Object.entries(set)) if (!done.has(k) && v !== undefined && v !== "") out.push([k, v]);
  return out;
}

const NOTE_PC: Record<string, number> = { c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11 };

/** An SFZ key: a MIDI number or a note name (c4 = 60, c#4, db4, c-1 = 0). */
export function parseSfzKey(v: string | undefined): number | undefined {
  if (v === undefined) return undefined;
  if (/^-?\d+$/.test(v)) {
    const n = Number(v);
    return n >= 0 && n <= 127 ? n : undefined;
  }
  const m = /^([a-g])(#|b)?(-?\d+)$/i.exec(v);
  if (!m) return undefined;
  const n = (Number(m[3]) + 1) * 12 + NOTE_PC[m[1].toLowerCase()] + (m[2] === "#" ? 1 : m[2] ? -1 : 0);
  return n >= 0 && n <= 127 ? n : undefined;
}

const fnum = (v: string | undefined, d = 0) => {
  const n = v === undefined ? NaN : Number(v);
  return Number.isFinite(n) ? n : d;
};

export function parseSfzRegion(key: string, value: string): Zone | null {
  const ops = parseOpcodes(value);
  const sample = opcode(ops, "sample");
  if (!sample) return null;
  const single = parseSfzKey(opcode(ops, "key"));
  const lo = parseSfzKey(opcode(ops, "lokey")) ?? single ?? 0;
  const hi = parseSfzKey(opcode(ops, "hikey")) ?? single ?? 127;
  return {
    key,
    lo,
    hi,
    velLo: fnum(opcode(ops, "lovel"), 0),
    velHi: fnum(opcode(ops, "hivel"), 127),
    root: parseSfzKey(opcode(ops, "pitch_keycenter")) ?? single ?? 60,
    tune: fnum(opcode(ops, "transpose")) + fnum(opcode(ops, "tune") ?? opcode(ops, "pitch")) / 100,
    volume: fnum(opcode(ops, "volume") ?? opcode(ops, "gain")),
    pan: fnum(opcode(ops, "pan")) / 100,
    sample,
  };
}

/** Writes the zone's fields over the old opcodes, keeping every other opcode as it was. */
export function formatSfzRegion(z: Zone, old = ""): string {
  const ops = parseOpcodes(old);
  const semis = Math.trunc(z.tune);
  const cents = Math.round((z.tune - semis) * 100);
  const n = (x: number) => String(clampKey(x));
  const next = withOpcodes(ops, {
    sample: z.sample,
    key: undefined,
    lokey: n(z.lo),
    hikey: n(z.hi),
    pitch_keycenter: n(z.root),
    lovel: z.velLo !== 0 ? n(z.velLo) : undefined,
    hivel: z.velHi !== 127 ? n(z.velHi) : undefined,
    transpose: semis ? String(semis) : undefined,
    tune: cents ? String(cents) : undefined,
    pitch: undefined,
    volume: z.volume ? num(z.volume, 1) : undefined,
    gain: undefined,
    pan: z.pan ? num(z.pan * 100, 1) : undefined,
  });
  // The sample first, as the studio and most SFZ files write it.
  next.sort((a, b) => Number(b[0] === "sample") - Number(a[0] === "sample"));
  return formatOpcodes(next);
}

export const SFZ_REGIONS: ZoneFormat = { prefix: "region.", parse: parseSfzRegion, format: formatSfzRegion };

/** The zone format a device kind stores its zones in. */
export function zoneFormat(kind: string): ZoneFormat | null {
  if (kind === "synth.sampler") return SAMPLER_ZONES;
  if (kind === "synth.multisampler") return SFZ_REGIONS;
  return null;
}

/** Every zone in a device's data, in key order. Entries that do not parse are left out. */
export function zonesOf(format: ZoneFormat, data: Record<string, string> | undefined): Zone[] {
  return Object.entries(data ?? {})
    .filter(([k, v]) => k.startsWith(format.prefix) && v.trim() !== "")
    .map(([k, v]) => format.parse(k, v))
    .filter((z): z is Zone => z !== null)
    .sort((a, b) => a.lo - b.lo || a.velLo - b.velLo || a.key.localeCompare(b.key));
}

/** A data key for a new zone named after its sample, unused in `data`. */
export function newZoneKey(format: ZoneFormat, sample: string, data: Record<string, string> | undefined): string {
  const file = sample.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? "zone";
  const base = file.replace(/\.[A-Za-z0-9]+$/, "").toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_+|_+$/g, "") || "zone";
  let key = `${format.prefix}${base}`;
  for (let i = 2; data?.[key]; i++) key = `${format.prefix}${base}_${i}`;
  return key;
}

/**
 * The keys a sample dropped on `key` covers. Alone it takes that key; `split` spreads it over
 * the free keys around it, half-way to the nearest zones on either side (every zone counts, at
 * any velocity), or just the key when one already covers it.
 */
export function dropRange(key: number, zones: readonly Zone[], split: boolean): [number, number] {
  if (!split || zones.some((z) => key >= z.lo && key <= z.hi)) return [key, key];
  const below = Math.max(-1, ...zones.filter((z) => z.hi < key).map((z) => z.hi));
  const above = Math.min(128, ...zones.filter((z) => z.lo > key).map((z) => z.lo));
  const lo = below < 0 ? 0 : key - Math.floor((key - below - 1) / 2);
  const hi = above > 127 ? 127 : key + Math.floor((above - key - 1) / 2);
  return [lo, hi];
}

/** The commands for samples dropped on `key`: one new zone each, on consecutive keys. */
export function dropZoneCommands(device: Id, format: ZoneFormat, data: Record<string, string> | undefined, key: number, samples: readonly string[], split: boolean): Command[] {
  const zones = zonesOf(format, data);
  const taken = { ...(data ?? {}) };
  const cmds: Command[] = [];
  samples.forEach((sample, i) => {
    const k = clampKey(key + i);
    const [lo, hi] = samples.length > 1 ? [k, k] : dropRange(k, zones, split);
    const z: Zone = { key: newZoneKey(format, sample, taken), lo, hi, velLo: 0, velHi: 127, root: k, tune: 0, volume: 0, pan: 0, sample };
    const value = format.format(z, "");
    taken[z.key] = value;
    cmds.push({ type: "set_device_data", device, key: z.key, value });
  });
  return cmds;
}

/** One edited zone, as the one command that rewrites its entry. Ranges are put in order. */
export function editZoneCommand(device: Id, format: ZoneFormat, old: string, z: Zone): Command {
  const fixed: Zone = {
    ...z,
    lo: clampKey(Math.min(z.lo, z.hi)),
    hi: clampKey(Math.max(z.lo, z.hi)),
    velLo: clampKey(Math.min(z.velLo, z.velHi)),
    velHi: clampKey(Math.max(z.velLo, z.velHi)),
    root: clampKey(z.root),
    pan: Math.max(-1, Math.min(1, z.pan)),
  };
  return { type: "set_device_data", device, key: z.key, value: format.format(fixed, old) };
}

/** An SFZ opcode edit of a region (loop mode, loop points, trigger), as one command. */
export function editOpcodeCommand(device: Id, key: string, old: string, set: Record<string, string | undefined>): Command {
  return { type: "set_device_data", device, key, value: formatOpcodes(withOpcodes(parseOpcodes(old), set)) };
}

export type ZoneEdge = "lo" | "hi" | "velLo" | "velHi";

/** A zone with one edge dragged to `at` (a key or a velocity); it stops at the opposite edge. */
export function dragZoneEdge(z: Zone, edge: ZoneEdge, at: number): Zone {
  const v = clampKey(at);
  if (edge === "lo") return { ...z, lo: Math.min(v, z.hi) };
  if (edge === "hi") return { ...z, hi: Math.max(v, z.lo) };
  if (edge === "velLo") return { ...z, velLo: Math.min(v, z.velHi) };
  return { ...z, velHi: Math.max(v, z.velLo) };
}
