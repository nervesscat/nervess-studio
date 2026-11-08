// What the status bar's right half says, as pure functions: audio format, buffer, free disk
// and the project's save state, and the labels of the output device list.

import type { AudioInfo, DiskInfo, OutputDevice, ProjectFileStatus } from "../../api/types";

/** "48 kHz", "44.1 kHz". */
export function formatRate(hz: number): string {
  if (!(hz > 0)) return "—";
  const k = hz / 1000;
  return `${Number.isInteger(k) ? k : k.toFixed(1)} kHz`;
}

/** "256 smp · 5.3 ms": frames per callback and the latency they add; "—" before the first. */
export function formatBuffer(frames: number, hz: number): string {
  if (!(frames > 0) || !(hz > 0)) return "—";
  return `${frames} smp · ${((frames / hz) * 1000).toFixed(1)} ms`;
}

/** "12.4 GB", "820 MB": binary units, as file managers show them. */
export function formatBytes(n: number): string {
  if (!Number.isFinite(n) || n < 0) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = n;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 || i === 0 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

/** Under this much room, recordings and autosaves are at risk: the disk reads as a warning. */
export const LOW_DISK_BYTES = 2 * 1024 ** 3;

export type DiskLevel = "ok" | "low" | "unknown";

export function diskLevel(d: DiskInfo | null): DiskLevel {
  if (!d || d.free_bytes === null) return "unknown";
  const tight = d.total_bytes ? d.free_bytes / d.total_bytes < 0.03 : false;
  return d.free_bytes < LOW_DISK_BYTES || tight ? "low" : "ok";
}

export type SaveState = "saved" | "unsaved" | "never";

/** Saved to its file; changed since; or never saved (a new project, autosaved only). */
export function saveState(file: ProjectFileStatus | undefined): SaveState {
  if (!file?.path) return "never";
  return file.dirty ? "unsaved" : "saved";
}

export const SAVE_LABEL: Record<SaveState, string> = {
  saved: "Saved",
  unsaved: "Unsaved changes",
  never: "Not saved yet",
};

/** A device's entry in the status bar's list. */
export function deviceLabel(d: OutputDevice): string {
  return d.default ? `${d.name} (system default)` : d.name;
}

/** The audio segment's tooltip. */
export function describeOutput(a: AudioInfo): string {
  const dev = a.device ?? `Silent clock${a.fallback ? ` (${a.fallback})` : ""}`;
  return [
    `Output: ${dev}`,
    `${formatRate(a.sample_rate)}, ${a.channels} ch`,
    `Buffer: ${formatBuffer(a.block_frames, a.sample_rate)}`,
    `${a.xruns} dropout${a.xruns === 1 ? "" : "s"} since the output opened`,
  ].join("\n");
}
