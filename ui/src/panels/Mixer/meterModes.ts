// Pure maths for the mixer's console-style meter modes: what each mode draws, where a level sits
// on its scale, the scale's marks and the colour zones. No React or canvas here.

import type { Id, MeterFrame, StereoLevel } from "../../api/types";
import { clamp } from "../../components/scale";
import { STALE_MS } from "./helpers";

/** How a channel strip's meter reads: peak, RMS, both, or a K-system scale (RMS, re-zeroed). */
export type MeterMode = "peak" | "rms" | "peak-rms" | "k20" | "k14" | "k12";

export const METER_MODES: readonly { value: MeterMode; label: string; title: string }[] = [
  { value: "peak", label: "Peak", title: "Peak level, -60..+6 dBFS" },
  { value: "rms", label: "RMS", title: "RMS level (average loudness), -60..+6 dBFS" },
  { value: "peak-rms", label: "Peak+RMS", title: "RMS bar with a line at the peak, -60..+6 dBFS" },
  { value: "k20", label: "K-20", title: "K-20: RMS, 0 on the scale = -20 dBFS (film, wide dynamics)" },
  { value: "k14", label: "K-14", title: "K-14: RMS, 0 on the scale = -14 dBFS (most music)" },
  { value: "k12", label: "K-12", title: "K-12: RMS, 0 on the scale = -12 dBFS (broadcast, loud)" },
];

export const DEFAULT_METER_MODE: MeterMode = "peak";

export const isMeterMode = (v: unknown): v is MeterMode => METER_MODES.some((m) => m.value === v);

/** The dBFS a K-scale reads as 0 (20, 14 or 12 dB below full scale), or null for the others. */
export function kReference(mode: MeterMode): number | null {
  return mode === "k20" ? -20 : mode === "k14" ? -14 : mode === "k12" ? -12 : null;
}

/** What the meter draws: the bar is the peak or the RMS; `peakLine` marks the peak over an RMS bar. */
export function meterShows(mode: MeterMode): { bar: "peak" | "rms"; peakLine: boolean } {
  if (mode === "peak") return { bar: "peak", peakLine: false };
  if (mode === "rms") return { bar: "rms", peakLine: false };
  return { bar: "rms", peakLine: true };
}

/** The bottom of every scale (dB below its zero). */
const FLOOR = -60;
/** K-scales start 40 K units below their zero. */
const K_FLOOR = -40;

/** The dBFS range a mode's meter spans, bottom to top. K-scales top out at full scale (0 dBFS). */
export function meterRange(mode: MeterMode): { min: number; max: number } {
  const ref = kReference(mode);
  return ref === null ? { min: FLOOR, max: 6 } : { min: ref + K_FLOOR, max: 0 };
}

/** dBFS → 0..1 height on the mode's meter (linear in dB). */
export function modeNorm(mode: MeterMode, dbfs: number): number {
  if (!Number.isFinite(dbfs)) return 0;
  const { min, max } = meterRange(mode);
  return clamp((dbfs - min) / (max - min), 0, 1);
}

/** Mirrors the meter's layout: a clip light of this height and a 1 px gap above the bar. */
export const MODE_CLIP_H = 3;

/** The y (px, top-down) of a dBFS level on a meter `height` px tall, as the canvas draws it. */
export function modeY(mode: MeterMode, dbfs: number, height: number): number {
  const top = MODE_CLIP_H + 1;
  const bar = Math.max(0, height - top);
  return top + (1 - modeNorm(mode, dbfs)) * bar;
}

/** Labelled marks per scale, in the scale's own units (dB for peak/RMS, K units for K-scales). */
const DB_MARKS = [6, 0, -6, -12, -24, -36, -48, -60];
const K_MARKS: Record<"k20" | "k14" | "k12", number[]> = {
  k20: [20, 12, 4, 0, -4, -10, -20, -30, -40],
  k14: [14, 8, 4, 0, -4, -10, -20, -30, -40],
  k12: [12, 8, 4, 0, -4, -10, -20, -30, -40],
};

export interface ScaleTick {
  /** The mark's value in the scale's units. */
  value: number;
  /** Where it sits, in dBFS. */
  dbfs: number;
  /** The scale's zero: unity for dB scales, the K reference for K-scales. */
  zero: boolean;
  label: string;
  /** px from the top of a meter of the height asked for. */
  y: number;
}

/** A mark's label: "+4", "0", "-10". */
const label = (v: number): string => (v > 0 ? `+${v}` : String(v));

/** The scale's marks for a meter `height` px tall, top-down. */
export function modeTicks(mode: MeterMode, height: number): ScaleTick[] {
  const ref = kReference(mode);
  const marks = ref === null ? DB_MARKS : K_MARKS[mode as keyof typeof K_MARKS];
  return marks.map((value) => {
    const dbfs = (ref ?? 0) + value;
    return { value, dbfs, zero: value === 0, label: label(value), y: Math.round(modeY(mode, dbfs, height)) };
  });
}

/** The scale's unit, for its tooltip: "dBFS" or "K-14 (0 = -14 dBFS)". */
export function scaleTitle(mode: MeterMode): string {
  const ref = kReference(mode);
  return ref === null ? "dBFS" : `K${ref} scale: 0 = ${ref} dBFS`;
}

export type Zone = "ok" | "warn" | "hot";

/**
 * The colour zones of a mode's bar, bottom-up, in dBFS. Peak/RMS: green to -12, amber to -3, red
 * above. K-scales: green below their 0, amber 0..+4, red above +4.
 */
export function modeZones(mode: MeterMode): { lo: number; hi: number; zone: Zone }[] {
  const { min, max } = meterRange(mode);
  const ref = kReference(mode);
  const [a, b] = ref === null ? [-12, -3] : [ref, ref + 4];
  return [
    { lo: min, hi: a, zone: "ok" },
    { lo: a, hi: b, zone: "warn" },
    { lo: b, hi: max, zone: "hot" },
  ];
}

/** The zone a dBFS level falls in. */
export function zoneOf(mode: MeterMode, dbfs: number): Zone {
  const z = modeZones(mode);
  return dbfs >= z[2].lo ? "hot" : dbfs >= z[1].lo ? "warn" : "ok";
}

/** RMS ballistics: seconds for the RMS bar to cover ~63% of a step (a VU-like integration). */
export const RMS_TAU_S = 0.3;

/** One step of the RMS bar's integration (linear levels), `dt` seconds after the last. */
export function smoothRms(prev: number, target: number, dt: number, tau = RMS_TAU_S): number {
  if (!(dt > 0)) return prev;
  return prev + (target - prev) * (1 - Math.exp(-dt / tau));
}

/** A track's (or the master's) RMS from the latest frame, or null when stale or not sent. */
export function rmsFrom(frame: MeterFrame | null, at: number, now: number, key: Id | "master"): StereoLevel | null {
  if (!frame || now - at > STALE_MS) return null;
  return (key === "master" ? frame.master_rms : frame.track_rms?.[String(key)]) ?? null;
}

/** Where the mixer keeps its meter mode. */
export const METER_MODE_KEY = "nervess.mixer.meterMode";

type KeyValue = Pick<Storage, "getItem" | "setItem">;
const store = (): KeyValue | undefined => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
};

/** The saved meter mode; peak when nothing (or nothing valid) is stored. */
export function loadMeterMode(s: KeyValue | undefined = store()): MeterMode {
  try {
    const v = s?.getItem(METER_MODE_KEY);
    return isMeterMode(v) ? v : DEFAULT_METER_MODE;
  } catch {
    return DEFAULT_METER_MODE;
  }
}

/** Saves the meter mode; a blocked or full storage is ignored. */
export function saveMeterMode(mode: MeterMode, s: KeyValue | undefined = store()): void {
  try {
    s?.setItem(METER_MODE_KEY, mode);
  } catch {
    // Private window or blocked storage: the choice just is not remembered.
  }
}
