import type { RecordLatency } from "../../api/types";

/** The devices' latency as the Input tab shows it: "in 10.7 · out 5.3 ms", "?" where one is unreported, nothing where both are. */
export function latencyText(l: RecordLatency | undefined): string {
  if (!l || (l.input_ms == null && l.output_ms == null)) return "";
  const v = (x: number | null) => (x == null ? "?" : (Math.round(x * 10) / 10).toFixed(1));
  return `devices: in ${v(l.input_ms)} · out ${v(l.output_ms)} ms`;
}
