// Pure helpers for the per-track and per-device CPU readouts (mixer strips, rack cards).

import type { Id, MeterFrame } from "../api/types";

/** A frame older than this is no reading (the studio stops sending once nothing sounds). */
export const CPU_STALE_MS = 300;

/** What a readout shows CPU for: a device, a track, or the master chain. */
export type CpuScope = { device: Id } | { track: Id | "master" };

/** The share of the real-time budget `scope` cost in the latest frame; null when stale or not sent. */
export function liveCpu(frame: MeterFrame | null, at: number, now: number, scope: CpuScope): number | null {
  if (!frame?.cpu || now - at > CPU_STALE_MS) return null;
  const cpu = frame.cpu;
  let v: number | undefined;
  if ("device" in scope) v = cpu.devices[String(scope.device)] ?? 0;
  else v = scope.track === "master" ? cpu.master : (cpu.tracks[String(scope.track)] ?? 0);
  return Number.isFinite(v) && v >= 0 ? v : null;
}

/** "0.4%", "3.1%", "27%": one decimal under 10%, clamped at 999%; blank for no reading. */
export function cpuShareText(share: number | null): string {
  if (share === null || !Number.isFinite(share) || share < 0) return "";
  const pct = share * 100;
  if (pct < 9.95) return `${pct.toFixed(1)}%`;
  return `${Math.min(999, Math.round(pct))}%`;
}

/** How heavy one device or track is: from 10% of the deadline worth a look, from 25% hot. */
export function cpuShareBand(share: number | null): "" | "warn" | "hot" {
  if (share === null || !(share >= 0.1)) return "";
  return share >= 0.25 ? "hot" : "warn";
}
