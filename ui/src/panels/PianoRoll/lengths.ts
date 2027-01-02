// The piano roll's Length submenu: fixed lengths, legato with a gap, and scaling. Pure.

import type { Note } from "../../api/types";
import { MIN_LENGTH } from "./geometry";
import { TOGETHER } from "./harmony";

const tidy = (b: number) => Math.round(b * 1e6) / 1e6;

export type LengthOp = { kind: "fixed"; beats: number } | { kind: "bar" } | { kind: "legato"; gap: number } | { kind: "scale"; factor: number };

/** Each note `beats` long. */
export const fixedLength = (notes: readonly Note[], beats: number): Note[] => notes.map((n) => ({ ...n, length: tidy(Math.max(MIN_LENGTH, beats)) }));

/**
 * Each note runs to the next later start of any note in `all` (chords share it, also when their
 * notes start a hair apart), less `gap`; the
 * last ones keep their length. Never shorter than the shortest note.
 */
export function legatoWithGap(notes: readonly Note[], all: readonly Note[], gap: number): Note[] {
  const starts = [...new Set(all.map((n) => n.start))].sort((a, b) => a - b);
  return notes.map((n) => {
    const next = starts.find((s) => s >= n.start + TOGETHER);
    return next === undefined ? n : { ...n, length: tidy(Math.max(MIN_LENGTH, next - n.start - gap)) };
  });
}

export const scaleLength = (notes: readonly Note[], factor: number): Note[] => notes.map((n) => ({ ...n, length: tidy(Math.max(MIN_LENGTH, n.length * factor)) }));

/** `bar` is the length of a bar where the clip stands. */
export function applyLength(op: LengthOp, notes: readonly Note[], all: readonly Note[], bar: number): Note[] {
  switch (op.kind) {
    case "fixed":
      return fixedLength(notes, op.beats);
    case "bar":
      return fixedLength(notes, bar);
    case "legato":
      return legatoWithGap(notes, all, op.gap);
    case "scale":
      return scaleLength(notes, op.factor);
  }
}

export const LENGTH_ENTRIES: readonly { label: string; op: LengthOp }[] = [
  { label: "1/32", op: { kind: "fixed", beats: 0.125 } },
  { label: "1/16", op: { kind: "fixed", beats: 0.25 } },
  { label: "1/8", op: { kind: "fixed", beats: 0.5 } },
  { label: "1/4", op: { kind: "fixed", beats: 1 } },
  { label: "1/2", op: { kind: "fixed", beats: 2 } },
  { label: "1 bar", op: { kind: "bar" } },
  { label: "Legato (touching)", op: { kind: "legato", gap: 0 } },
  { label: "Legato, 1/64 gap", op: { kind: "legato", gap: 1 / 16 } },
  { label: "Legato, 1/32 gap", op: { kind: "legato", gap: 1 / 8 } },
  { label: "Legato, overlap a 1/64", op: { kind: "legato", gap: -1 / 16 } },
  { label: "Double (×2)", op: { kind: "scale", factor: 2 } },
  { label: "Halve (×½)", op: { kind: "scale", factor: 0.5 } },
];
