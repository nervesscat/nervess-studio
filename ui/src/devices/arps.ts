// Tracker arpeggios as steps, for drawing. The chord names map to the semitone steps the chip
// synths cycle through; this mirrors `ARPS` in crates/studio-synths/src/chip.rs (and the
// shorter lists in gameboy.rs and sid.rs, which use the same names). Choice labels do not
// carry intervals, so a name missing here draws no steps. Change both together.

import type { ParamInfo } from "../api/types";

export const ARP_INTERVALS: Record<string, readonly number[]> = {
  Off: [0],
  Major: [0, 4, 7],
  Minor: [0, 3, 7],
  Octave: [0, 12],
  Power: [0, 7, 12],
  Maj7: [0, 4, 7, 11],
  Min7: [0, 3, 7, 10],
  Sus4: [0, 5, 7],
  Dim: [0, 3, 6],
  Fourth: [0, 5],
};

/** The semitone offset at each of `columns` steps, the pattern cycled; null for unknown names. */
export function arpSteps(label: string, columns = 16): number[] | null {
  const iv = ARP_INTERVALS[label];
  if (!iv) return null;
  return Array.from({ length: columns }, (_, i) => iv[i % iv.length]);
}

/** One step's length at `hz` steps a second. */
export const stepMs = (hz: number): number => 1000 / Math.max(hz, 0.1);

export interface ArpLayout {
  arp: ParamInfo;
  rate?: ParamInfo;
}

/** An "Arpeggio" choice naming chords this module knows, with an "Arp Rate" in Hz. */
export function arpLayout(params: readonly ParamInfo[]): ArpLayout | null {
  const arp = params.find((p) => p.unit === "choice" && (p.name.toLowerCase() === "arpeggio" || p.id === "arp"));
  if (!arp || !arp.choices.some((c) => c !== "Off" && c in ARP_INTERVALS)) return null;
  const rate = params.find((p) => p.unit === "hz" && (p.name.toLowerCase() === "arp rate" || p.id === "arp_rate"));
  return { arp, rate };
}
