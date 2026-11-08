import type { ProjectSummary } from "../../api/types";

/** "3:25" (or "1:02:05" past an hour) from seconds. */
export function clock(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** "128 bpm · 4/4 · 3:25 · 6 tracks, 24 clips". */
export function describeSummary(s: ProjectSummary): string {
  const bpm = Number.isInteger(s.tempo_bpm) ? s.tempo_bpm : s.tempo_bpm.toFixed(1);
  const n = (k: number, one: string) => `${k} ${one}${k === 1 ? "" : "s"}`;
  return `${bpm} bpm · ${s.time_signature[0]}/${s.time_signature[1]} · ${clock(s.duration_secs)} · ${n(s.tracks, "track")}, ${n(s.clips, "clip")}`;
}
