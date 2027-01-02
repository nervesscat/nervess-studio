// Musical time maths shared by the panels. Beats are quarter notes (the model's `Beats`).

export type TimeSig = [number, number];

/** Ticks per beat in the position display (bars:beats:ticks). */
export const TICKS_PER_BEAT = 96;

/** Length of one bar in beats (quarter notes): 4/4 → 4, 6/8 → 3, 3/4 → 3. */
export function beatsPerBar([num, den]: TimeSig): number {
  return (num * 4) / den;
}

/** Length of one time-signature beat in quarter notes: x/4 → 1, x/8 → 0.5. */
export function sigBeat([, den]: TimeSig): number {
  return 4 / den;
}

export type SnapId = "auto" | "none" | "bar" | "beat" | "1/2" | "1/3" | "1/4" | "1/6" | "1/8" | "1/16";

export const SNAP_OPTIONS: { id: SnapId; label: string }[] = [
  { id: "auto", label: "Auto (zoom)" },
  { id: "none", label: "None" },
  { id: "bar", label: "Bar" },
  { id: "beat", label: "Beat" },
  { id: "1/2", label: "1/2 beat" },
  { id: "1/3", label: "1/3 beat" },
  { id: "1/4", label: "1/4 beat" },
  { id: "1/6", label: "1/6 beat" },
  { id: "1/8", label: "1/8 beat" },
  { id: "1/16", label: "1/16 beat" },
];

/**
 * The snap grid in beats (0 = no snap). Fractions are of a time-signature beat. "auto" follows
 * the zoom (`pxPerBeat`): the finest of 1/16 beat … 16 bars at least `minPx` wide.
 */
export function snapStep(snap: SnapId, sig: TimeSig = [4, 4], pxPerBeat?: number, minPx = 12): number {
  switch (snap) {
    case "auto": {
      const unit = sigBeat(sig);
      if (!pxPerBeat) return unit;
      const bar = beatsPerBar(sig);
      // Under eighths too narrow to tell apart, quarters before whole bars (7/8, 6/8).
      const steps = [unit / 16, unit / 8, unit / 4, unit / 2, unit, ...(unit < 1 && bar > 1 ? [1] : []), bar, bar * 2, bar * 4, bar * 8, bar * 16];
      return steps.find((s) => s * pxPerBeat >= minPx) ?? steps[steps.length - 1];
    }
    case "none":
      return 0;
    case "bar":
      return beatsPerBar(sig);
    case "beat":
      return sigBeat(sig);
    default: {
      const d = Number(snap.split("/")[1]);
      return sigBeat(sig) / d;
    }
  }
}

/** Snaps `beats` to the grid `step` (0 = unchanged). */
export function snapTo(beats: number, step: number, mode: "round" | "floor" | "ceil" = "round"): number {
  if (!(step > 0)) return beats;
  const n = beats / step;
  // A little tolerance so 2.9999999 floors to 3, not 2.
  const k = mode === "round" ? Math.round(n) : mode === "floor" ? Math.floor(n + 1e-6) : Math.ceil(n - 1e-6);
  return roundBeats(k * step);
}

/** Trims floating noise (1/3 steps) to a stable value. */
export function roundBeats(b: number): number {
  return Math.round(b * 1e6) / 1e6;
}

export interface Position {
  bar: number; // 1-based
  beat: number; // 1-based, in time-signature beats
  tick: number; // 0..TICKS_PER_BEAT-1
}

export function toPosition(beats: number, sig: TimeSig = [4, 4]): Position {
  const b = Math.max(0, beats);
  const perBar = beatsPerBar(sig);
  const unit = sigBeat(sig);
  const bar = Math.floor(b / perBar + 1e-9);
  const inBar = Math.max(0, b - bar * perBar);
  const beat = Math.floor(inBar / unit + 1e-9);
  const tick = Math.min(TICKS_PER_BEAT - 1, Math.max(0, Math.floor(((inBar - beat * unit) / unit) * TICKS_PER_BEAT + 1e-6)));
  return { bar: bar + 1, beat: beat + 1, tick };
}

/** "3:2:048" style bars:beats:ticks. */
export function formatPosition(beats: number, sig: TimeSig = [4, 4]): string {
  const p = toPosition(beats, sig);
  return `${p.bar}:${p.beat}:${String(p.tick).padStart(3, "0")}`;
}

/** Parses "bar[:beat[:tick]]" (also "." separators) to beats; null when it is not a position. */
export function parsePosition(text: string, sig: TimeSig = [4, 4]): number | null {
  const parts = text.trim().split(/[:.]/).filter((s) => s !== "");
  if (parts.length === 0 || parts.length > 3) return null;
  const nums = parts.map(Number);
  if (nums.some((n) => !Number.isFinite(n) || n < 0)) return null;
  const [bar, beat = 1, tick = 0] = nums;
  if (bar < 1 || beat < 1) return null;
  return roundBeats((bar - 1) * beatsPerBar(sig) + (beat - 1) * sigBeat(sig) + (tick / TICKS_PER_BEAT) * sigBeat(sig));
}

/** Clock time "m:ss.cs" for `beats` at `bpm`. */
export function formatClock(beats: number, bpm: number): string {
  const s = Math.max(0, (beats * 60) / bpm);
  const m = Math.floor(s / 60);
  const rest = s - m * 60;
  return `${m}:${rest.toFixed(2).padStart(5, "0")}`;
}

/** Where the playhead is now, extrapolated from the last report while playing. */
export function playheadAt(
  report: { playing: boolean; position_beats: number; at: number },
  now: number,
  bpm: number,
  loop?: [number, number] | null,
): number {
  if (!report.playing) return report.position_beats;
  let b = report.position_beats + (Math.max(0, now - report.at) / 60000) * bpm;
  if (loop && loop[1] > loop[0] && report.position_beats < loop[1] && b >= loop[1]) {
    const len = loop[1] - loop[0];
    b = loop[0] + ((b - loop[0]) % len);
  }
  return b;
}

/** dB of a linear amplitude, floored at `floor`. */
export function gainToDb(g: number, floor = -60): number {
  return g > 0 ? Math.max(floor, 20 * Math.log10(g)) : floor;
}
