// Envelopes found in a device's params, drawn and dragged as a curve. Two shapes are known:
// ADSR (params named Attack/A, Decay/D, Sustain/S, Release/R) and DX-style rate/level
// (R1..R4 with L1..L4: rate 0 is slowest, the note holds at L3 and releases to L4).
// Positions are worked out on the params' own 0..1 scale (`toNorm`), so a log-scaled time
// param drags the way its knob does.

import type { ParamInfo } from "../../../api/types";
import { clamp, fromNorm, toNorm } from "../../../components";

export type Envelope =
  | { kind: "adsr"; attack: ParamInfo; decay: ParamInfo; sustain: ParamInfo; release: ParamInfo }
  | { kind: "rl"; rates: ParamInfo[]; levels: ParamInfo[] };

const named = (params: readonly ParamInfo[], ...names: string[]) =>
  params.find((p) => names.some((n) => p.name.toLowerCase() === n || p.id.toLowerCase().endsWith(`_${n}`) || p.id.toLowerCase() === n));

/** The envelope among `params` (one group's), if they hold one. */
export function findEnvelope(params: readonly ParamInfo[]): Envelope | null {
  const attack = named(params, "attack", "a");
  const decay = named(params, "decay", "d");
  const sustain = named(params, "sustain", "s");
  const release = named(params, "release", "r");
  if (attack && decay && sustain && release) return { kind: "adsr", attack, decay, sustain, release };
  const rates = [1, 2, 3, 4].map((k) => named(params, `r${k}`));
  const levels = [1, 2, 3, 4].map((k) => named(params, `l${k}`));
  if (rates.every(Boolean) && levels.every(Boolean)) return { kind: "rl", rates: rates as ParamInfo[], levels: levels as ParamInfo[] };
  return null;
}

/** Params an envelope covers (to leave out of the knob rows next to it, if wanted). */
export const envelopeParams = (e: Envelope): ParamInfo[] => (e.kind === "adsr" ? [e.attack, e.decay, e.sustain, e.release] : [...e.rates, ...e.levels]);

/** A point of the curve; a handle when it moves params. */
export interface EnvPoint {
  x: number;
  y: number;
  /** Param moved by horizontal drag; `invert` when dragging right lowers it (a rate). */
  xParam?: ParamInfo;
  invert?: boolean;
  /** Param moved by vertical drag (a level). */
  yParam?: ParamInfo;
}

export interface EnvGeometry {
  /** Width of one time segment at its param's maximum. */
  seg: number;
  /** Width of the sustain plateau. */
  hold: number;
  height: number;
}

/**
 * The curve's points in pixels (y down), from values by param id. Handles come with the
 * params they move; the first point (and ADSR's sustain end) are fixed.
 */
export function envelopePoints(e: Envelope, value: (p: ParamInfo) => number, g: EnvGeometry): EnvPoint[] {
  const n = (p: ParamInfo) => toNorm(value(p), p);
  const y = (level: number) => g.height * (1 - clamp(level, 0, 1));
  if (e.kind === "adsr") {
    const xa = n(e.attack) * g.seg;
    const xd = xa + n(e.decay) * g.seg;
    const xs = xd + g.hold;
    const xr = xs + n(e.release) * g.seg;
    const s = n(e.sustain);
    return [
      { x: 0, y: y(0) },
      { x: xa, y: y(1), xParam: e.attack },
      { x: xd, y: y(s), xParam: e.decay, yParam: e.sustain },
      { x: xs, y: y(s) },
      { x: xr, y: y(0), xParam: e.release },
    ];
  }
  const pts: EnvPoint[] = [{ x: 0, y: y(n(e.levels[3])) }];
  let x = 0;
  e.rates.forEach((r, k) => {
    // A segment's length falls as its rate rises; a little stays so every handle is reachable.
    x += (0.08 + 0.92 * (1 - n(r))) * g.seg;
    if (k === 3) {
      const last = pts[pts.length - 1];
      pts.push({ x: last.x + g.hold, y: last.y });
      x += g.hold;
    }
    pts.push({ x, y: y(n(e.levels[k])), xParam: r, invert: true, yParam: e.levels[k] });
  });
  return pts;
}

/** Total width of the curve at its params' maxima (for sizing the drawing). */
export const envelopeWidth = (e: Envelope, g: EnvGeometry): number => (e.kind === "adsr" ? 3 * g.seg + g.hold : 4 * g.seg + g.hold);

/**
 * New values after dragging a handle by (dx, dy) pixels from where it started (`start`:
 * values at drag start). Only the handle's own params change.
 */
export function dragHandle(pt: EnvPoint, start: (p: ParamInfo) => number, dx: number, dy: number, g: EnvGeometry): Record<string, number> {
  const out: Record<string, number> = {};
  if (pt.xParam) {
    const p = pt.xParam;
    const per = pt.invert ? -1 / (0.92 * g.seg) : 1 / g.seg;
    out[p.id] = fromNorm(clamp(toNorm(start(p), p) + dx * per, 0, 1), p);
  }
  if (pt.yParam) {
    const p = pt.yParam;
    out[p.id] = fromNorm(clamp(toNorm(start(p), p) - dy / g.height, 0, 1), p);
  }
  return out;
}

/** SVG path through the points. */
export const envelopePath = (pts: readonly EnvPoint[]): string => pts.map((p, i) => `${i ? "L" : "M"}${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join("");
