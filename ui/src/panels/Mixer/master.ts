// The mixer's master section: integrated loudness and loudness range since its own reset,
// gathered from the momentary and short-term readings each meter frame carries. Pure, no DOM;
// the histograms are fixed-size, so a long session never grows them.

/** Readings below this are silence and never count (the BS.1770 absolute gate). */
export const ABS_GATE = -70;
/** Above this a reading is clipped into the top bin. */
const TOP = 10;
/** Histogram resolution, LU. */
const BIN = 0.1;
const BINS = Math.round((TOP - ABS_GATE) / BIN) + 1;

/** Counts of momentary and short-term readings, rounded to 0.1 LU. */
export interface LoudnessLog {
  momentary: Float64Array;
  shortTerm: Float64Array;
}

export const emptyLog = (): LoudnessLog => ({ momentary: new Float64Array(BINS), shortTerm: new Float64Array(BINS) });

/** Forgets everything, in place (the reset button). */
export function clearLog(log: LoudnessLog): void {
  log.momentary.fill(0);
  log.shortTerm.fill(0);
}

const binOf = (lufs: number): number => Math.min(BINS - 1, Math.round((lufs - ABS_GATE) / BIN));
const lufsOf = (bin: number): number => ABS_GATE + bin * BIN;
const power = (lufs: number): number => Math.pow(10, lufs / 10);

function add(h: Float64Array, v: number | null | undefined) {
  if (v === null || v === undefined || !Number.isFinite(v) || v < ABS_GATE) return;
  h[binOf(v)] += 1;
}

/** One frame's readings folded in, in place. Missing or gated readings are skipped. */
export function addReading(log: LoudnessLog, momentary: number | null | undefined, shortTerm: number | null | undefined): void {
  add(log.momentary, momentary);
  add(log.shortTerm, shortTerm);
}

/** The power mean, in LUFS, of the bins at or above `gate`; null when none are. */
function powerMean(h: Float64Array, gate: number): number | null {
  let n = 0;
  let sum = 0;
  for (let i = Math.max(0, binOf(gate)); i < BINS; i++) {
    if (!h[i] || lufsOf(i) < gate) continue;
    n += h[i];
    sum += h[i] * power(lufsOf(i));
  }
  return n > 0 ? 10 * Math.log10(sum / n) : null;
}

/** Integrated loudness since the reset: momentary readings, absolutely then relatively (-10 LU) gated. */
export function integratedOf(log: LoudnessLog): number | null {
  const ungated = powerMean(log.momentary, ABS_GATE);
  return ungated === null ? null : powerMean(log.momentary, ungated - 10);
}

/**
 * Loudness range since the reset (EBU Tech 3342): the spread between the 10th and 95th
 * percentiles of the short-term readings that pass the -20 LU relative gate. Null without data.
 */
export function rangeOf(log: LoudnessLog): number | null {
  const h = log.shortTerm;
  const mean = powerMean(h, ABS_GATE);
  if (mean === null) return null;
  const from = Math.max(0, binOf(mean - 20));
  let n = 0;
  for (let i = from; i < BINS; i++) if (lufsOf(i) >= mean - 20) n += h[i];
  if (n === 0) return null;
  const pct = (p: number): number => {
    const want = p * n;
    let seen = 0;
    for (let i = from; i < BINS; i++) {
      if (lufsOf(i) < mean - 20) continue;
      seen += h[i];
      if (seen >= want && h[i] > 0) return lufsOf(i);
    }
    return lufsOf(BINS - 1);
  };
  return Math.max(0, pct(0.95) - pct(0.1));
}

/** A loudness range as text: "7.4", or "—" when there is none. */
export const fmtLu = (lu: number | null): string => (lu === null || !Number.isFinite(lu) ? "—" : lu.toFixed(1));
