// The tempo lane's model: the song's tempo and meter at the start and every change, as flags,
// and the commands that add, edit, move and remove them. Pure.

import type { Command, MeterChange, TempoChange } from "../../api/types";
import type { TimeSig } from "../../lib/time";

export type Flag =
  | { kind: "start"; beat: 0; bpm: number; sig: TimeSig }
  | { kind: "tempo"; beat: number; bpm: number }
  | { kind: "meter"; beat: number; sig: TimeSig };

/** Height of the tempo lane. */
export const TEMPO_H = 16;

export function flags(bpm: number, sig: TimeSig, tempos: readonly TempoChange[] = [], meters: readonly MeterChange[] = []): Flag[] {
  const out: Flag[] = [{ kind: "start", beat: 0, bpm, sig }];
  for (const t of tempos) out.push({ kind: "tempo", beat: t.beat, bpm: t.bpm });
  for (const m of meters) out.push({ kind: "meter", beat: m.beat, sig: [m.numerator, m.denominator] });
  // At one beat, the meter flag comes after the tempo flag.
  return out.sort((a, b) => a.beat - b.beat || (a.kind === "meter" ? 1 : 0) - (b.kind === "meter" ? 1 : 0));
}

const fmtBpm = (bpm: number) => String(Math.round(bpm * 100) / 100);

export function label(f: Flag): string {
  if (f.kind === "start") return `${fmtBpm(f.bpm)} · ${f.sig[0]}/${f.sig[1]}`;
  if (f.kind === "tempo") return `♩${fmtBpm(f.bpm)}`;
  return `${f.sig[0]}/${f.sig[1]}`;
}

/** Typed text as a tempo ("140", "92.5") or a meter ("7/8"); null when it is neither. */
export function parseEntry(text: string): { bpm: number } | { sig: TimeSig } | null {
  const t = text.trim();
  const m = /^(\d{1,2})\s*\/\s*(\d{1,2})$/.exec(t);
  if (m) {
    const [n, d] = [Number(m[1]), Number(m[2])];
    const pow2 = d > 0 && (d & (d - 1)) === 0;
    return n >= 1 && n <= 32 && pow2 && d <= 32 ? { sig: [n, d] } : null;
  }
  const bpm = Number(t.replace(",", "."));
  return t !== "" && Number.isFinite(bpm) && bpm >= 20 && bpm <= 999 ? { bpm } : null;
}

/** The commands that put `entry` at `beat` (at 0: the start tempo or meter). */
export function setCommand(entry: { bpm: number } | { sig: TimeSig }, beat: number): Command {
  if ("bpm" in entry) return beat <= 0 ? { type: "set_tempo", bpm: entry.bpm } : { type: "add_tempo_change", beat, bpm: entry.bpm };
  const [numerator, denominator] = entry.sig;
  return beat <= 0
    ? { type: "set_time_signature", numerator, denominator }
    : { type: "add_meter_change", beat, numerator, denominator };
}

export function removeCommand(f: Flag): Command | null {
  if (f.kind === "tempo") return { type: "remove_tempo_change", beat: f.beat };
  if (f.kind === "meter") return { type: "remove_meter_change", beat: f.beat };
  return null;
}

/** Moving a change to `beat`: remove it, then add it there (one batch); null if it stays. */
export function moveCommands(f: Flag, beat: number): Command[] | null {
  if (f.kind === "start" || beat <= 0 || Math.abs(beat - f.beat) < 1e-9) return null;
  const entry = f.kind === "tempo" ? { bpm: f.bpm } : { sig: f.sig };
  return [removeCommand(f)!, setCommand(entry, beat)];
}
