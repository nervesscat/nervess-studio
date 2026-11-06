// Which params a view draws, read from the device's own description (groups, names, units).
// Views never list a device's params: they find them by role, so a new EQ or compressor with
// the usual names gets a curve without touching this folder.

import type { ParamInfo } from "../api/types";
import { butterworthQs, highPass, highShelf, lowPass, lowShelf, peaking, type Biquad } from "./curves";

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
  /** Cuts: on/off and slope (index 0 = 12 dB/oct, 1 = 24). */
  on?: ParamInfo;
  slope?: ParamInfo;
  kind: "band" | "lowcut" | "highcut";
}

export interface EqLayout {
  bands: EqBand[];
  output?: ParamInfo;
}

/** "Band N" groups with Freq and Gain, plus "Low Cut" / "High Cut" groups: a parametric EQ. */
export function eqLayout(params: readonly ParamInfo[]): EqLayout | null {
  const groups = [...new Set(params.map((p) => p.group))];
  const bands: EqBand[] = [];
  for (const g of groups) {
    const ps = inGroup(params, g);
    const freq = byName(ps, "freq", "frequency");
    if (!freq || freq.unit !== "hz") continue;
    const m = /^band\s*(\d+)$/i.exec(g.trim());
    if (m) {
      const gain = byName(ps, "gain");
      if (!gain) continue;
      bands.push({ key: m[1], label: m[1], freq, gain, q: byName(ps, "q"), shape: byName(ps, "shape"), kind: "band" });
    } else if (/low\s*cut|high\s*pass|hpf/i.test(g)) {
      bands.push({ key: "lc", label: "LC", freq, on: ps.find((p) => p.unit === "toggle"), slope: byName(ps, "slope"), kind: "lowcut" });
    } else if (/high\s*cut|low\s*pass|lpf/i.test(g)) {
      bands.push({ key: "hc", label: "HC", freq, on: ps.find((p) => p.unit === "toggle"), slope: byName(ps, "slope"), kind: "highcut" });
    }
  }
  if (bands.filter((b) => b.kind === "band").length < 2) return null;
  return { bands, output: byName(params, "output") };
}

/** A band's filter sections at the given values (empty when it is off or flat). */
export function bandSections(b: EqBand, v: (p: ParamInfo) => number, bandIndex: number): Biquad[] {
  const hz = v(b.freq);
  if (b.kind !== "band") {
    if (b.on && v(b.on) < 0.5) return [];
    const order = b.slope && Math.round(v(b.slope)) >= 1 ? 4 : 2;
    return butterworthQs(order).map((q) => (b.kind === "lowcut" ? highPass(hz, q) : lowPass(hz, q)));
  }
  const gain = b.gain ? v(b.gain) : 0;
  const q = b.q ? v(b.q) : Math.SQRT1_2;
  const shelf = b.shape && Math.round(v(b.shape)) >= 1;
  // A shelf on the lowest band is a low shelf, on any other a high shelf.
  if (shelf) return [bandIndex === 0 ? lowShelf(hz, q, gain) : highShelf(hz, q, gain)];
  return [peaking(hz, q, gain)];
}

export interface CompLayout {
  threshold: ParamInfo;
  ratio: ParamInfo;
  knee?: ParamInfo;
  makeup?: ParamInfo;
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
  return {
    threshold,
    ratio,
    knee: byName(params, "knee"),
    makeup: byName(params, "makeup", "makeup gain", "output"),
    attack: byName(params, "attack"),
    release: byName(params, "release"),
  };
}

export interface FilterLayout {
  cutoff: ParamInfo;
  resonance?: ParamInfo;
  mode?: ParamInfo;
  slope?: ParamInfo;
}

/** A Cutoff in Hz (with Resonance, Mode, Slope when present): a filter response. */
export function filterLayout(params: readonly ParamInfo[]): FilterLayout | null {
  const cutoff = byName(params, "cutoff");
  if (!cutoff || cutoff.unit !== "hz") return null;
  const group = inGroup(params, cutoff.group);
  return {
    cutoff,
    resonance: byName(group, "resonance", "res", "q", "emphasis"),
    mode: group.find((p) => p.unit === "choice" && /mode|type/i.test(p.name)),
    slope: byName(group, "slope"),
  };
}
