// The piano roll's Select submenu: pick notes by what they are, within the selection when there
// is one (else among all notes). Pure functions from notes to the ids to select.

import type { Id, Note } from "../../api/types";
import { chordsOf } from "./harmony";
import { inScale } from "./geometry";

export type SelectRule =
  | { kind: "every"; n: number; offset?: number }
  | { kind: "top" }
  | { kind: "bottom" }
  | { kind: "offGrid"; grid: number }
  | { kind: "onGrid"; grid: number }
  | { kind: "velocityBelow"; v: number }
  | { kind: "velocityAbove"; v: number }
  | { kind: "samePitch"; pitches: readonly number[] }
  | { kind: "outOfKey"; root: number; scale: string }
  | { kind: "shorterThan"; beats: number };

const onGrid = (b: number, g: number) => g > 0 && Math.abs(b / g - Math.round(b / g)) * g < 1e-6;

/** The ids of `notes` the rule picks. "Every" counts in time order (chords count once). */
export function selectBy(notes: readonly Note[], rule: SelectRule): Set<Id> {
  const pick = (f: (n: Note) => boolean) => new Set(notes.filter(f).map((n) => n.id));
  switch (rule.kind) {
    case "every": {
      const out = new Set<Id>();
      chordsOf(notes).forEach((chord, i) => {
        if ((i - (rule.offset ?? 0)) % rule.n === 0) chord.forEach((n) => out.add(n.id));
      });
      return out;
    }
    case "top":
      return new Set(chordsOf(notes).map((c) => c[c.length - 1].id));
    case "bottom":
      return new Set(chordsOf(notes).map((c) => c[0].id));
    case "offGrid":
      return pick((n) => !onGrid(n.start, rule.grid));
    case "onGrid":
      return pick((n) => onGrid(n.start, rule.grid));
    case "velocityBelow":
      return pick((n) => n.velocity < rule.v);
    case "velocityAbove":
      return pick((n) => n.velocity > rule.v);
    case "samePitch":
      return pick((n) => rule.pitches.includes(n.pitch));
    case "outOfKey":
      return pick((n) => !inScale(n.pitch, rule.root, rule.scale));
    case "shorterThan":
      return pick((n) => n.length < rule.beats - 1e-9);
  }
}

export interface SelectEntry {
  label: string;
  rule: (ctx: { grid: number; root: number; scale: string; selection: readonly Note[] }) => SelectRule;
}

export const SELECT_ENTRIES: readonly SelectEntry[] = [
  { label: "Every 2nd note", rule: () => ({ kind: "every", n: 2 }) },
  { label: "Every 2nd, from the 2nd", rule: () => ({ kind: "every", n: 2, offset: 1 }) },
  { label: "Every 4th note", rule: () => ({ kind: "every", n: 4 }) },
  { label: "Top note of each chord", rule: () => ({ kind: "top" }) },
  { label: "Bottom note of each chord", rule: () => ({ kind: "bottom" }) },
  { label: "Off the grid", rule: ({ grid }) => ({ kind: "offGrid", grid: grid || 0.25 }) },
  { label: "On the grid", rule: ({ grid }) => ({ kind: "onGrid", grid: grid || 0.25 }) },
  { label: "Quiet (velocity under 50%)", rule: () => ({ kind: "velocityBelow", v: 0.5 }) },
  { label: "Loud (velocity over 80%)", rule: () => ({ kind: "velocityAbove", v: 0.8 }) },
  { label: "Shorter than the grid", rule: ({ grid }) => ({ kind: "shorterThan", beats: grid || 0.25 }) },
  { label: "Out of key", rule: ({ root, scale }) => ({ kind: "outOfKey", root, scale }) },
  { label: "Same pitches as the selection", rule: ({ selection }) => ({ kind: "samePitch", pitches: [...new Set(selection.map((n) => n.pitch))] }) },
];
