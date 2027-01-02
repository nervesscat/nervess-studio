// Which params a view draws, read from the device's own description (groups, names, units).
// Views never list a device's params: they find them by role, so a new EQ or compressor with
// the usual names gets a curve without touching this folder.

import type { ParamInfo } from "../api/types";
import { bandPass, butterworthCut, compressorOut, expanderOut, highPass, highShelf, lowPass, lowShelf, notch, peaking, slopeOrder, type Biquad } from "./curves";

const byName = (params: readonly ParamInfo[], ...names: string[]) =>
  params.find((p) => names.some((n) => p.name.toLowerCase() === n || p.id.toLowerCase() === n || p.id.toLowerCase().endsWith(`_${n}`)));

const inGroup = (params: readonly ParamInfo[], group: string) => params.filter((p) => p.group === group);

export interface EqBand {
  /** 1-based band number, or "lc" / "hc" for the cuts. */
  key: string;
  label: string;
  freq: ParamInfo;
  gain?: ParamInfo;
  q?: ParamInfo;
  /** Bell / Shelf choice (index 1 = shelf). */
  shape?: ParamInfo;
  /** What the band is, by name: bell, a shelf, a cut, a notch, a band pass or a tilt. */
  type?: ParamInfo;
  /** A Bell switch (on = bell, off = shelf), as console EQs have on their outer bands. */
  bell?: ParamInfo;
  /** On/off, and a cut's slope (index 0 = 12 dB/oct, 1 = 24). */
  on?: ParamInfo;
  slope?: ParamInfo;
  /** How far the band moves by itself when it gets loud: a dynamic EQ's, whose shelves keep Q at 1 or under. */
  range?: ParamInfo;
  kind: "band" | "lowcut" | "highcut";
}

export interface EqLayout {
  bands: EqBand[];
  output?: ParamInfo;
  /** Turns every band's gain up or down together (1 = as set). */
  scale?: ParamInfo;
}

/** "Band N" groups with Freq and Gain, plus "Low Cut" / "High Cut" groups: a parametric EQ. */
export function eqLayout(params: readonly ParamInfo[]): EqLayout | null {
  const groups = [...new Set(params.map((p) => p.group))];
  const bands: EqBand[] = [];
  for (const g of groups) {
    const ps = inGroup(params, g);
    bands.push(...prefixedBands(ps));
    const freq = byName(ps, "freq", "frequency");
    if (!freq || freq.unit !== "hz") continue;
    const m = /^band\s*(\d+)$/i.exec(g.trim());
    if (m) {
      const gain = byName(ps, "gain");
      if (!gain) continue;
      bands.push({ key: m[1], label: m[1], freq, gain, q: byName(ps, "q"), shape: byName(ps, "shape"), type: byName(ps, "type"), on: byName(ps, "on"), slope: byName(ps, "slope"), range: byName(ps, "range"), kind: "band" });
    } else if (/low\s*cut|high\s*pass|hpf/i.test(g)) {
      bands.push({ key: "lc", label: "LC", freq, on: ps.find((p) => p.unit === "toggle"), slope: byName(ps, "slope"), kind: "lowcut" });
    } else if (/high\s*cut|low\s*pass|lpf/i.test(g)) {
      bands.push({ key: "hc", label: "HC", freq, on: ps.find((p) => p.unit === "toggle"), slope: byName(ps, "slope"), kind: "highcut" });
    }
  }
  // Cuts named on their own ("High-Pass", "HPF"), wherever they are grouped.
  for (const p of params) {
    if (p.unit !== "hz" || bands.some((b) => b.freq === p)) continue;
    const kind = /^(high-?\s?pass|hpf)$/i.test(p.name) ? "lowcut" : /^(low-?\s?pass|lpf)$/i.test(p.name) ? "highcut" : null;
    if (!kind) continue;
    const tag = kind === "lowcut" ? /^(hpf|high-?\s?pass) slope$/i : /^(lpf|low-?\s?pass) slope$/i;
    bands.push({ key: kind === "lowcut" ? "lc" : "hc", label: kind === "lowcut" ? "LC" : "HC", freq: p, slope: params.find((x) => tag.test(x.name)), kind });
  }
  if (bands.filter((b) => b.kind === "band").length < 2) return null;
  return { bands, output: byName(params, "output", "output trim"), scale: byName(params, "gain scale") };
}

/** Bands named by prefix inside one group: "LF Freq", "LF Gain", "LF Q", "LF Bell". */
function prefixedBands(ps: readonly ParamInfo[]): EqBand[] {
  const out: EqBand[] = [];
  for (const freq of ps) {
    const m = /^(.+?)\s+(freq|frequency)$/i.exec(freq.name);
    if (!m || freq.unit !== "hz") continue;
    const pre = m[1].toLowerCase();
    const named = (n: string) => ps.find((p) => p.name.toLowerCase() === `${pre} ${n}`);
    const gain = named("gain");
    if (!gain || gain.unit !== "db") continue;
    out.push({ key: pre, label: m[1].slice(0, 3), freq, gain, q: named("q"), bell: named("bell"), kind: "band" });
  }
  return out;
}

/** A cut's filter order from its slope choice (2 poles when it has none). */
function cutOrder(b: EqBand, v: (p: ParamInfo) => number): number {
  if (!b.slope) return 2;
  const i = Math.round(v(b.slope));
  return slopeOrder(b.slope.choices[i] ?? "") ?? (i >= 1 ? 4 : 2);
}

/** What a typed band is at the given values: "Bell", "Low Shelf", "Low Cut"...; null without a Type. */
export const bandType = (b: EqBand, v: (p: ParamInfo) => number): string | null => (b.type ? b.type.choices[Math.round(v(b.type))] ?? null : null);

/** Whether the band has a gain to set as it is: cuts, notches and band passes have none. */
export const hasGain = (b: EqBand, v: (p: ParamInfo) => number): boolean =>
  !!b.gain && !/cut|notch|pass/i.test(bandType(b, v) ?? "");

/** A band's filter sections at the given values (empty when it is off or flat); `scale` is the EQ's gain scale. */
export function bandSections(b: EqBand, v: (p: ParamInfo) => number, bandIndex: number, scale = 1): Biquad[] {
  const hz = v(b.freq);
  if (b.on && v(b.on) < 0.5) return [];
  if (b.kind !== "band") return butterworthCut(b.kind === "lowcut" ? "high" : "low", hz, cutOrder(b, v));
  const gain = b.gain ? v(b.gain) * scale : 0;
  const q = b.q ? v(b.q) : Math.SQRT1_2;
  switch (bandType(b, v)?.toLowerCase()) {
    case undefined: break;
    case "low shelf": return [lowShelf(hz, b.range ? Math.min(q, 1) : q, gain)];
    case "high shelf": return [highShelf(hz, b.range ? Math.min(q, 1) : q, gain)];
    case "low cut": return b.slope ? butterworthCut("high", hz, cutOrder(b, v)) : [highPass(hz, q)];
    case "high cut": return b.slope ? butterworthCut("low", hz, cutOrder(b, v)) : [lowPass(hz, q)];
    case "notch": return [notch(hz, q)];
    case "band pass": return [bandPass(hz, q)];
    // Turns around its frequency: the lows by half the gain one way, the highs the other.
    case "tilt": return [lowShelf(hz, q, -gain / 2), highShelf(hz, q, gain / 2)];
    default: return [peaking(hz, q, gain)];
  }
  const shelf = b.shape ? Math.round(v(b.shape)) >= 1 : b.bell ? v(b.bell) < 0.5 : false;
  // A shelf on the lowest band is a low shelf, on any other a high shelf.
  if (shelf) return [bandIndex === 0 ? lowShelf(hz, q, gain) : highShelf(hz, q, gain)];
  return [peaking(hz, q, gain)];
}

export interface CompLayout {
  threshold: ParamInfo;
  ratio: ParamInfo;
  knee?: ParamInfo;
  makeup?: ParamInfo;
  /** Makes up half of what it takes from a full-scale signal, on top of Makeup. */
  auto?: ParamInfo;
  /** An expander's: works below the threshold, by this much at the most. */
  range?: ParamInfo;
  /** An expander's Downward / Upward. */
  direction?: ParamInfo;
  attack?: ParamInfo;
  release?: ParamInfo;
}

/** Threshold (dB) and a single Ratio: a compressor's transfer curve. */
export function compLayout(params: readonly ParamInfo[]): CompLayout | null {
  const threshold = byName(params, "threshold");
  const ratios = params.filter((p) => p.unit === "ratio" && /ratio/i.test(p.name));
  // One curve per device: a multiband's per-band ratios get no single transfer curve.
  const ratio = ratios.length === 1 ? ratios[0] : undefined;
  if (!threshold || !ratio || threshold.unit !== "db") return null;
  const direction = params.find((p) => p.unit === "choice" && p.choices.includes("Downward") && p.choices.includes("Upward"));
  return {
    threshold,
    ratio,
    knee: byName(params, "knee"),
    makeup: byName(params, "makeup", "makeup gain", "output"),
    auto: byName(params, "auto makeup"),
    ...(direction && { direction, range: byName(params, "range") }),
    attack: byName(params, "attack"),
    release: byName(params, "release"),
  };
}

/** The output level (dB) for an input level, as the device's params stand, before its make-up. */
export function compOut(c: CompLayout, v: (p: ParamInfo) => number, inDb: number): number {
  const knee = c.knee ? v(c.knee) : 0;
  return c.direction
    ? expanderOut(inDb, v(c.threshold), v(c.ratio), knee, c.range ? v(c.range) : Infinity, v(c.direction) >= 0.5)
    : compressorOut(inDb, v(c.threshold), v(c.ratio), knee);
}

/** The gain (dB) put back after it. */
export const makeupDb = (c: CompLayout, v: (p: ParamInfo) => number): number =>
  (c.makeup?.unit === "db" ? v(c.makeup) : 0) + (c.auto && v(c.auto) >= 0.5 ? -compOut(c, v, 0) / 2 : 0);

/**
 * A Threshold or Ceiling in dB, or an optical leveler's Peak Reduction, on a device that draws
 * no transfer curve: a dynamics meter.
 */
export function isDynamics(params: readonly ParamInfo[]): boolean {
  if (compLayout(params) !== null) return false;
  return params.some((p) => (p.unit === "db" && /^(threshold|ceiling)$/i.test(p.name)) || /^peak\s*reduction$/i.test(p.name));
}
