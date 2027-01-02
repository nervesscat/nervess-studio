// What the delay and reverb views draw: echo taps from time and feedback (stereo, ping-pong or
// mono), note divisions against the tempo, and a reverb's decay envelope. Pure maths, no React.

import type { ParamInfo } from "../api/types";

/** Quarter-note beats in a division label: "1/4" = 1, "1/8." = 0.75, "1/4T" = 2/3. */
export function divisionBeats(label: string): number | null {
  const m = /^\s*(\d+)\s*\/\s*(\d+)\s*([.dT]?)/i.exec(label);
  if (!m) return null;
  const base = (4 * Number(m[1])) / Number(m[2]);
  const mod = m[3] === "." || m[3].toLowerCase() === "d" ? 1.5 : m[3].toUpperCase() === "T" ? 2 / 3 : 1;
  return base * mod;
}

/** A division's length in ms at `bpm`. */
export const divisionMs = (label: string, bpm: number): number => (60_000 / Math.max(bpm, 1)) * (divisionBeats(label) ?? 1);

/** The division (index into `labels`) closest to `ms` at `bpm`, by ratio. */
export function nearestDivision(labels: readonly string[], ms: number, bpm: number): number {
  let best = 0;
  let err = Infinity;
  labels.forEach((l, i) => {
    if (divisionBeats(l) === null) return;
    const e = Math.abs(Math.log(divisionMs(l, bpm) / Math.max(ms, 1e-3)));
    if (e < err) [best, err] = [i, e];
  });
  return best;
}

export type EchoMode = "stereo" | "pingpong" | "mono";

export function echoModeOf(label: string | undefined): EchoMode {
  const l = (label ?? "").toLowerCase();
  if (l.includes("ping")) return "pingpong";
  if (l.includes("mono")) return "mono";
  return "stereo";
}

export interface Tap {
  /** Ms after the dry hit. */
  ms: number;
  side: "L" | "R" | "C";
  /** Level against the first echo (linear, 1 = first echo). */
  gain: number;
}

/**
 * The echoes inside `spanMs`, as fx.delay makes them: the left line at `ms`, the right at
 * `ms × (1 + offset)`, each repeat `feedback` quieter. Ping-pong feeds the input to the left
 * and crosses sides on every repeat; mono is one line heard in both.
 */
export function delayTaps(mode: EchoMode, ms: number, offset: number, feedback: number, spanMs: number, maxTaps = 32): Tap[] {
  const tl = Math.max(ms, 1);
  const tr = Math.max(ms * (1 + offset), 1);
  const taps: Tap[] = [];
  const fb = Math.max(feedback, 0);
  if (mode === "pingpong") {
    let t = 0;
    for (let n = 0; n < maxTaps; n++) {
      const left = n % 2 === 0;
      t += left ? tl : tr;
      if (t > spanMs) break;
      taps.push({ ms: t, side: left ? "L" : "R", gain: fb ** n });
      if (fb === 0) break;
    }
    return taps;
  }
  const lines: [number, Tap["side"]][] = mode === "mono" ? [[tl, "C"]] : [[tl, "L"], [tr, "R"]];
  for (const [t, side] of lines)
    for (let n = 0; n < maxTaps && (n + 1) * t <= spanMs; n++) {
      taps.push({ ms: (n + 1) * t, side, gain: fb ** n });
      if (fb === 0) break;
    }
  return taps.sort((a, b) => a.ms - b.ms);
}

/** "2+3" → [2, 3]: the playing heads of a tape echo, by their distance from the recording one. */
export const headsOf = (label: string): number[] | null => (/^\d(\+\d)*$/.test(label) ? label.split("+").map(Number) : null);

/**
 * The echoes of a tape loop, as fx.tape_echo makes them: each playing head repeats what the tape
 * holds at its distance (`ms` for the first), and all of them are recorded again. One head plays
 * in the middle, two left and right, three left, middle and right, as far apart as `width`.
 */
export function tapeTaps(heads: readonly number[], ms: number, feedback: number, width: number, spanMs: number): Tap[] {
  const pans = heads.length === 1 ? [0] : heads.length === 2 ? [-0.7, 0.7] : [-0.8, 0, 0.8];
  const tape = [1];
  const taps: Tap[] = [];
  let first = 0;
  for (let n = 1; n <= 200 && n * ms <= spanMs; n++) {
    const heard = (side: number) => heads.reduce((sum, h, i) => sum + (tape[n - h] ?? 0) * (1 + side * (pans[i] ?? 0) * width), 0) / heads.length;
    const l = heard(-1), r = heard(1);
    tape.push((feedback * (l + r)) / 2);
    if (l + r <= 0) continue;
    first ||= Math.max(l, r);
    taps.push({ ms: n * ms, side: "L", gain: l / first }, { ms: n * ms, side: "R", gain: r / first });
  }
  return taps;
}

/** Linear gain to dB, floored. */
export const toDb = (g: number, floor = -120): number => (g > 0 ? Math.max(20 * Math.log10(g), floor) : floor);

/** A round axis length (ms) at least `ms` long: 1, 2, 5 steps. */
export function niceSpan(ms: number): number {
  const steps = [1, 2, 5];
  for (let mag = 10; ; mag *= 10) for (const s of steps) if (s * mag >= ms) return s * mag;
}

/**
 * A reverb's level (dB) `ms` after the hit: silent through the predelay, then down 60 dB over
 * the decay time (RT60), a straight line in dB.
 */
export function reverbDb(ms: number, predelayMs: number, decayS: number): number {
  if (ms < predelayMs) return -Infinity;
  return (-60 * (ms - predelayMs)) / Math.max(decayS * 1000, 1);
}

/** Early reflection times (ms after the predelay) for a room of `size` 0..1: a fixed, sparse pattern. */
export const earlyTimes = (size: number): number[] =>
  [0.07, 0.15, 0.22, 0.34, 0.41, 0.55, 0.68, 0.86, 1].map((f) => f * (12 + 70 * Math.min(Math.max(size, 0), 1)));

const find = (params: readonly ParamInfo[], ...names: string[]) =>
  params.find((p) => names.some((n) => p.name.toLowerCase() === n || p.id.toLowerCase() === n || p.id.toLowerCase().endsWith(`_${n}`)));

export interface DelayLayout {
  time: ParamInfo;
  feedback: ParamInfo;
  mode?: ParamInfo;
  /** A tape echo's Mode: which heads play. */
  heads?: ParamInfo;
  width?: ParamInfo;
  offset?: ParamInfo;
  sync?: ParamInfo;
  division?: ParamInfo;
  mix?: ParamInfo;
}

/** A Time in ms and a Feedback: an echo diagram. */
export function delayLayout(params: readonly ParamInfo[]): DelayLayout | null {
  // By its whole name: "Min Delay" is how far a flanger sweeps, not an echo.
  const time = params.find((p) => [p.id, p.name.toLowerCase()].some((n) => ["time", "delay", "delay time"].includes(n)));
  const feedback = find(params, "feedback", "repeats", "regen", "regeneration", "intensity");
  if (!time || time.unit !== "ms" || !feedback) return null;
  const sync = find(params, "sync");
  const division = find(params, "division", "div");
  return {
    time,
    feedback,
    mode: params.find((p) => p.unit === "choice" && /mode/i.test(p.name) && p.choices.some((c) => /ping|mono|stereo/i.test(c))),
    heads: params.find((p) => p.unit === "choice" && p.choices.length > 0 && p.choices.every((c) => headsOf(c))),
    width: find(params, "width"),
    offset: find(params, "offset", "r offset"),
    sync: sync?.unit === "toggle" ? sync : undefined,
    division: division?.unit === "choice" ? division : undefined,
    mix: find(params, "mix", "dry/wet", "wet"),
  };
}

export interface ReverbLayout {
  decay: ParamInfo;
  predelay?: ParamInfo;
  sync?: ParamInfo;
  division?: ParamInfo;
  early?: ParamInfo;
  size?: ParamInfo;
  mix?: ParamInfo;
}

/** A Decay in seconds (with Predelay in ms when present): a decay envelope. */
export function reverbLayout(params: readonly ParamInfo[]): ReverbLayout | null {
  const decay = find(params, "decay", "decay time", "rt60");
  if (!decay || decay.unit !== "seconds") return null;
  const predelay = find(params, "predelay", "pre-delay", "pre delay");
  if (predelay && predelay.unit !== "ms") return null;
  const sync = find(params, "sync");
  const division = find(params, "division", "div");
  return {
    decay,
    predelay,
    // A sync here times the predelay, so only with one.
    sync: predelay && sync?.unit === "toggle" ? sync : undefined,
    division: predelay && division?.unit === "choice" ? division : undefined,
    early: find(params, "early", "early reflections", "er"),
    size: find(params, "size", "room size"),
    mix: find(params, "mix", "dry/wet", "wet"),
  };
}

type Value = (p: ParamInfo) => number;

/** A time param's length in ms: its own value, or its division at the tempo when synced. */
export function timeMs(time: ParamInfo, v: Value, bpm: number, sync?: ParamInfo, division?: ParamInfo): number {
  if (sync && division && v(sync) >= 0.5) return divisionMs(division.choices[Math.round(v(division))] ?? "", bpm);
  return v(time);
}

/** The edit that sets a time param to about `ms`: the nearest division when synced. */
export function timeEdit(ms: number, time: ParamInfo, v: Value, bpm: number, sync?: ParamInfo, division?: ParamInfo): Record<string, number> {
  if (sync && division && v(sync) >= 0.5) return { [division.id]: nearestDivision(division.choices, ms, bpm) };
  return { [time.id]: Math.min(Math.max(ms, time.min), time.max) };
}
