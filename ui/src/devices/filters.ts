// What the filter view draws: one or two filters read from a device's params, and their
// response as the devices compute it (state-variable, transistor ladder, MS-20), at the
// studio's sample rate. Pure maths, no React.

import type { ParamInfo } from "../api/types";
import { SAMPLE_RATE, svfModeOf } from "./curves";

type Value = (p: ParamInfo) => number;

export interface FilterPart {
  /** What to call it beside another one: "A", "HP"; empty when it is the only one. */
  label: string;
  cutoff: ParamInfo;
  resonance?: ParamInfo;
  mode?: ParamInfo;
  slope?: ParamInfo;
  /** What it does when no Mode says so. */
  fixed?: "low" | "high";
}

export interface FilterLayout {
  parts: FilterPart[];
  /** How two filters are joined ("Serial", "Parallel", "Split L/R"...), and their balance side by side. */
  routing?: ParamInfo;
  balance?: ParamInfo;
  /** A ladder's make-up for the level resonance takes from its low passes. */
  bass?: ParamInfo;
}

const byName = (params: readonly ParamInfo[], ...names: string[]) => params.find((p) => names.includes(p.name.toLowerCase()));

/** A Cutoff in Hz per group (with Resonance, Mode, Slope), or "HP Cutoff" and "LP Cutoff" with their Peaks. */
export function filterLayout(params: readonly ParamInfo[]): FilterLayout | null {
  const parts: FilterPart[] = [];
  for (const cutoff of params) {
    if (cutoff.unit !== "hz") continue;
    const group = params.filter((p) => p.group === cutoff.group);
    const name = cutoff.name.toLowerCase();
    if (name === "cutoff")
      parts.push({
        label: cutoff.group.replace(/^filter\s*/i, ""),
        cutoff,
        resonance: byName(group, "resonance", "res", "q", "emphasis"),
        mode: group.find((p) => p.unit === "choice" && /mode|type/i.test(p.name)),
        slope: byName(group, "slope"),
      });
    const pass = /^(hp|lp) cutoff$/.exec(name)?.[1];
    if (pass) parts.push({ label: pass.toUpperCase(), cutoff, resonance: byName(group, `${pass} peak`, `${pass} resonance`), fixed: pass === "hp" ? "high" : "low" });
  }
  if (!parts.length) return null;
  if (parts.length === 1) parts[0].label = "";
  return { parts, routing: byName(params, "routing"), balance: byName(params, "balance"), bass: byName(params, "bass comp") };
}

/** A complex number. */
type C = readonly [number, number];
const ONE: C = [1, 0];
const add = (a: C, b: C): C => [a[0] + b[0], a[1] + b[1]];
const scale = (a: C, k: number): C => [a[0] * k, a[1] * k];
const mul = (a: C, b: C): C => [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]];
const div = (a: C, b: C): C => scale(mul(a, [b[0], -b[1]]), 1 / Math.max(b[0] ** 2 + b[1] ** 2, 1e-30));
const db = (a: C): number => 10 * Math.log10(Math.max(a[0] ** 2 + a[1] ** 2, 1e-12));

/** `hz` against the cutoff, as the digital filter hears it. */
const against = (hz: number, cutoff: number, sr: number): number =>
  Math.tan((Math.PI * Math.min(hz, sr * 0.499)) / sr) / Math.tan((Math.PI * Math.min(Math.max(cutoff, 10), sr * 0.45)) / sr);

/** A state-variable filter at `w` (1 = the cutoff) with damping `k`. */
function svf(mode: ReturnType<typeof svfModeOf>, w: number, k: number): C {
  const d: C = [1 - w * w, k * w];
  switch (mode) {
    case "low": return div(ONE, d);
    case "high": return div([-w * w, 0], d);
    // Its peak sits at 0 dB whatever the resonance.
    case "band": return div([0, k * w], d);
    case "notch": return div([1 - w * w, 0], d);
    case "peak": return div([1 + w * w, 0], d);
  }
}

/** A ladder's mode: "LP 24", "HP 12", "BP 24"... */
const LADDER = /^(LP|HP|BP)\s*(\d+)$/i;

/** Four equal one-pole stages with the last fed back (`res` 0..1), tapped as the mode says. */
function ladder(pass: string, slope: number, w: number, res: number, bass: number): C {
  const p = div(ONE, [1, w]);
  const at = [ONE];
  for (let i = 1; i <= 4; i++) at.push(mul(at[i - 1], p));
  const k = 4.2 * res;
  const mix = (...g: number[]): C => g.reduce<C>((sum, x, i) => add(sum, scale(at[i], x)), [0, 0]);
  const loop = add(ONE, scale(at[4], k));
  if (pass === "LP") return scale(div(at[slope / 6], loop), 1 + bass * 0.25 * k);
  if (pass === "HP") return div(slope === 12 ? mix(1, -2, 1) : mix(1, -4, 6, -4, 1), loop);
  return div(slope === 12 ? mix(0, 2, -2) : mix(0, 0, 4, -8, 4), loop);
}

const choice = (p: ParamInfo | undefined, v: Value): string => (p ? p.choices[Math.round(v(p))] ?? "" : "");
const resonanceOf = (f: FilterPart, v: Value): number =>
  f.resonance ? (v(f.resonance) - f.resonance.min) / Math.max(f.resonance.max - f.resonance.min, 1e-6) : 0.3;

function partAt(l: FilterLayout, f: FilterPart, v: Value, hz: number, sr: number): C {
  const res = resonanceOf(f, v);
  const mode = choice(f.mode, v);
  const taps = LADDER.exec(mode);
  // The ladder runs at twice the rate.
  if (taps) return ladder(taps[1].toUpperCase(), Number(taps[2]), against(hz, v(f.cutoff), sr * 2), res, l.bass ? v(l.bass) : 0);
  const w = against(hz, v(f.cutoff), sr);
  if (f.fixed) return svf(f.fixed, w, Math.max(2 - 2.06 * res, 0.02));
  const m = svfModeOf(mode);
  const one = svf(m, w, 2 - 1.98 * res);
  // 24 dB: a plain stage first, the resonance on the second.
  return f.slope && Math.round(v(f.slope)) >= 1 && (m === "low" || m === "high") ? mul(svf(m, w, 2), one) : one;
}

/** Resonance turns the input down, so that its peak has room: by this much at the most. */
const PAD = { one: 0.5, two: 0.4, fixed: 0.35 };

/**
 * The device's response in dB at each frequency: one curve, or two where the filters work on
 * different sides (left and right, mid and side).
 */
export function filterCurves(l: FilterLayout, v: Value, freqs: readonly number[], sr = SAMPLE_RATE): number[][] {
  const res = Math.max(...l.parts.map((f) => resonanceOf(f, v)));
  const isLadder = l.parts.some((f) => LADDER.test(choice(f.mode, v)));
  const pad = isLadder ? 1 : 1 - res * (l.parts.some((f) => f.fixed) ? PAD.fixed : l.parts.length > 1 ? PAD.two : PAD.one);
  const routing = choice(l.routing, v).toLowerCase();
  const at = (f: FilterPart) => freqs.map((hz) => scale(partAt(l, f, v, hz, sr), pad));
  const all = l.parts.map(at);
  if (all.length < 2) return all.map((c) => c.map(db));
  if (routing.startsWith("split")) return all.map((c) => c.map(db));
  const bal = l.balance ? v(l.balance) : 0;
  const gains = [Math.min(1 - bal, 1) / 2, Math.min(1 + bal, 1) / 2];
  return [
    freqs.map((_, i) =>
      db(routing === "parallel" ? add(scale(all[0][i], gains[0]), scale(all[1][i], gains[1])) : scale(mul(all[0][i], all[1][i]), 1 / pad)),
    ),
  ];
}

/** One filter's own response in dB at `hz`, where its handle sits. */
export const partDb = (l: FilterLayout, f: FilterPart, v: Value, hz: number, sr = SAMPLE_RATE): number =>
  filterCurves({ ...l, parts: [f], routing: undefined }, v, [hz], sr)[0][0];
