// Which face suits a device, read from its params (groups, names, units) and, when given, a
// layout hint. Faces never list a device's params themselves: they arrange what it describes.

import type { DeviceInfo, ParamInfo } from "../../../api/types";
import { samplerPads } from "./pads";
import { drumLayout } from "./steps";

export interface FmOperator {
  op: number;
  name: string;
  params: ParamInfo[];
  /** Its output level param, if one is named so (fills the diagram box). */
  level?: ParamInfo;
}

export interface FmLayout {
  algorithm?: ParamInfo;
  feedback?: ParamInfo;
  ops: FmOperator[];
  /** Everything outside the operator groups except the algorithm. */
  globals: ParamInfo[];
}

const OP_GROUP = /^op(?:erator)?\s*(\d+)$/i;

/** Operator groups ("Op 1", "Operator 2"...) and an "Algorithm" choice: an FM synth. */
export function fmLayout(params: readonly ParamInfo[]): FmLayout | null {
  const ops = new Map<number, FmOperator>();
  const globals: ParamInfo[] = [];
  let algorithm: ParamInfo | undefined;
  for (const p of params) {
    const m = OP_GROUP.exec(p.group.trim());
    if (m) {
      const op = Number(m[1]);
      const o = ops.get(op) ?? { op, name: p.group, params: [] };
      o.params.push(p);
      if (!o.level && /^(output\s*)?level$/i.test(p.name)) o.level = p;
      ops.set(op, o);
    } else if (!algorithm && p.unit === "choice" && /algorithm/i.test(p.id + p.name)) algorithm = p;
    else globals.push(p);
  }
  if (ops.size < 2) return null;
  const feedback = globals.find((p) => /^feedback$/i.test(p.id) || /^feedback$/i.test(p.name));
  return { algorithm, feedback, ops: [...ops.values()].sort((a, b) => a.op - b.op), globals };
}

export type FaceKind = "fm" | "panel" | "drums" | "pads" | "zones";

/** Optional hints a device kind can carry: which face, and a panel's look. */
export interface FaceHint {
  face?: FaceKind | "none";
  /** A panel's colour scheme, after the instrument it is styled on. */
  theme?: "juno" | "moog" | "prophet" | "oberheim" | "yamaha" | "korg" | "chip";
  /**
   * Drum faces: the notes that play each sound, keyed by the sound's param group. The first is
   * what a new step writes; the rest are aliases a step also shows (GM 35 and 36 are both kick).
   */
  pads?: Record<string, number[]>;
  /**
   * Pad faces of a device with its own step sequencer: the choice param that picks the playing
   * pattern (its choices name the patterns) and the data key prefix each pattern's text is
   * stored under (`pattern.` + name).
   */
  sequencer?: { param: string; data: string };
}

/**
 * Looks, not params: the hardware a built-in device is styled on. A kind not listed here gets
 * the face its params suggest (or the generic knob rows).
 */
export const FACE_HINTS: Record<string, FaceHint> = {
  "synth.poly": { face: "panel", theme: "juno" },
  "synth.mono": { face: "panel", theme: "moog" },
  "synth.prophet": { face: "panel", theme: "prophet" },
  "synth.obx": { face: "panel", theme: "oberheim" },
  "synth.cs80": { face: "panel", theme: "yamaha" },
  "synth.jupiter": { face: "panel", theme: "juno" },
  "synth.ms20": { face: "panel", theme: "korg" },
  "synth.polysix": { face: "panel", theme: "korg" },
  "synth.memorymoog": { face: "panel", theme: "moog" },
  "synth.matrix": { face: "panel", theme: "oberheim" },
  "synth.acid": { face: "panel", theme: "juno" },
  "synth.sh101": { face: "panel", theme: "juno" },
  "synth.odyssey": { face: "panel", theme: "prophet" },
  "synth.taurus": { face: "panel", theme: "moog" },
  "synth.monopoly": { face: "panel", theme: "korg" },
  "synth.alphajuno": { face: "panel", theme: "juno" },
  "synth.proone": { face: "panel", theme: "prophet" },
  "synth.jx8p": { face: "panel", theme: "juno" },
  "synth.sem": { face: "panel", theme: "oberheim" },
  "synth.strings": { face: "panel", theme: "juno" },
  "synth.chip": { face: "panel", theme: "chip" },
  "synth.gameboy": { face: "panel", theme: "chip" },
  "synth.sid": { face: "panel", theme: "chip" },
  "synth.amiga": { face: "panel", theme: "chip" },
  // Zone maps: keys across, velocity up (their zones are data entries, not params).
  "synth.sampler": { face: "zones" },
  "synth.multisampler": { face: "zones" },
  "synth.drums": {
    face: "drums",
    pads: {
      Kick: [36, 35], Rim: [37], Snare: [38, 40], Clap: [39], "Closed Hat": [42, 44], "Open Hat": [46],
      "Low Tom": [43, 41], "Mid Tom": [47, 45], "High Tom": [48, 50], Cowbell: [56], Crash: [49, 57],
    },
  },
  // One row for the three toms and one for the congas: they share their knobs.
  "synth.drumkit": {
    face: "drums",
    pads: {
      Kick: [36, 35], Snare: [38, 40], Rim: [37], Clap: [39], Toms: [45, 41, 43, 47, 48, 50], "Closed Hat": [42, 44], "Open Hat": [46],
      Crash: [49, 57], Ride: [51, 59], Cowbell: [56], Tambourine: [54], Conga: [63, 62, 64],
    },
  },
  // Pad n plays on note 35 + n (GM 36..51); a pad grid with the step grid on a second tab.
  "synth.drumsampler": {
    face: "pads",
    pads: Object.fromEntries(Array.from({ length: 16 }, (_, i) => [`Pad ${i + 1}`, [36 + i]])),
  },
  // The same pads, and patterns A..H for its built-in sequencer.
  "synth.drummachine": {
    face: "pads",
    pads: Object.fromEntries(Array.from({ length: 16 }, (_, i) => [`Pad ${i + 1}`, [36 + i]])),
    sequencer: { param: "pattern", data: "pattern." },
  },
};

/** The face for a device: its hint, else FM when it looks like one, else none. */
export function faceFor(
  info: DeviceInfo,
  hints: Record<string, FaceHint> = FACE_HINTS,
): { face: FaceKind; theme?: FaceHint["theme"]; pads?: FaceHint["pads"]; sequencer?: FaceHint["sequencer"] } | null {
  const hint = hints[info.kind];
  if (hint?.face === "none") return null;
  if (hint?.face === "zones") return { face: "zones" };
  if (hint?.face === "pads") return samplerPads(info.params, hint.pads).length > 0 ? { face: "pads", pads: hint.pads, sequencer: hint.sequencer } : null;
  if (hint?.face === "drums") return drumLayout(info.params, hint.pads).pads.some((p) => p.note !== null) ? { face: "drums", pads: hint.pads } : null;
  if (hint?.face === "fm" || (!hint?.face && fmLayout(info.params))) return fmLayout(info.params) ? { face: "fm" } : null;
  if (hint?.face === "panel") return { face: "panel", theme: hint.theme };
  return null;
}
