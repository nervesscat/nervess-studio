import type { AudioInfo } from "../../api/types";

/** How loaded the audio thread is: under 60% fine, under 90% busy, above that dropouts loom. */
export type CpuBand = "ok" | "warn" | "hot";

export function cpuBand(load: number): CpuBand {
  if (!(load < 0.9)) return "hot";
  return load < 0.6 ? "ok" : "warn";
}

/** A gauge that rises at once and falls slowly, so a short spike stays readable. */
export function smoothLoad(prev: number, next: number, fall = 0.3): number {
  if (!Number.isFinite(next) || next < 0) return prev;
  return next >= prev ? next : prev + (next - prev) * fall;
}

/** "37%", clamped at 999% so a stalled device does not stretch the bar. */
export function formatCpu(load: number): string {
  if (!Number.isFinite(load) || load < 0) return "—";
  return `${Math.min(999, Math.round(load * 100))}%`;
}

/** The tooltip: what the studio plays on, how loaded, how many dropouts. */
export function describeAudio(a: AudioInfo | null, load: number): string {
  if (!a) return "Audio engine: not reachable";
  const out = a.device
    ? `${a.device}${a.host ? ` via ${a.host.toUpperCase()}` : ""}, ${(a.sample_rate / 1000).toFixed(1)} kHz, ${a.channels} ch`
    : `Silent clock (no audio device${a.fallback ? `: ${a.fallback}` : ""})`;
  const latency = a.device && a.output_latency_ms != null ? `, ${a.output_latency_ms.toFixed(1)} ms out` : "";
  const lines = [
    `DSP load ${formatCpu(load)} of the audio deadline`,
    out + latency,
    `${a.xruns} dropout${a.xruns === 1 ? "" : "s"} since the output opened`,
  ];
  if (a.latency_frames && a.sample_rate > 0) {
    lines.push(`Delay compensation: ${((a.latency_frames / a.sample_rate) * 1000).toFixed(1)} ms (${a.latency_frames} samples)`);
  }
  if (a.realtime && !a.realtime.realtime && a.realtime.via !== "unknown") {
    lines.push("The audio thread runs at normal priority (nervess doctor says how to fix it)");
  }
  const slow = (a.realtime?.workers ?? []).filter((w) => !w.realtime && w.via !== "unknown").length;
  if (slow) {
    lines.push(`${slow} render worker${slow === 1 ? " runs" : "s run"} at normal priority: a busy callback can wait on ${slow === 1 ? "it" : "them"}`);
  }
  if (a.stalled) lines.push("The device stopped calling back: reopening it");
  lines.push("Click to reopen the audio output; right-click for the audio settings");
  return lines.join("\n");
}
