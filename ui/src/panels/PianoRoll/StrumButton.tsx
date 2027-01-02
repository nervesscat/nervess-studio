// The piano roll's strum settings: a button beside Arp… and its popover, applied to the selected
// chords (or every chord) as one undo step.

import { useRef, useState } from "react";
import type { Note } from "../../api/types";
import { Popover, Select } from "../../components";
import { chordsOf } from "./harmony";
import { STRUM_DIRECTIONS, strumChords, type StrumDirection, type StrumOptions } from "./strum";

/** Spreads as note values (a 1/64 note is a sixteenth of a beat). */
const SPREADS = [
  { value: 1 / 32, label: "1/128 (tight)" },
  { value: 1 / 16, label: "1/64" },
  { value: 1 / 8, label: "1/32" },
  { value: 1 / 6, label: "1/16 triplet" },
  { value: 1 / 4, label: "1/16 (harp)" },
];
const TAPERS = [0, 0.1, 0.2, 0.3, 0.5];

let saved: StrumOptions = { spread: 1 / 32, direction: "Down", taper: 0.1 };

export interface StrumButtonProps {
  notes: readonly Note[];
  /** Commits the strummed notes over the originals (one undo step). */
  apply: (before: Note[], after: Note[]) => void;
}

export function StrumButton({ notes, apply }: StrumButtonProps) {
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [o, setO] = useState<StrumOptions>(saved);
  const set = (p: Partial<StrumOptions>) => setO((x) => (saved = { ...x, ...p }));
  const chords = chordsOf(notes).some((c) => c.length > 1);
  return (
    <>
      <button ref={anchor} className="pr-btn" title="Strum the selected chords (or every chord)" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        Strum…
      </button>
      <Popover anchor={anchor} open={open} onClose={() => setOpen(false)} title="Strum">
        <div className="pr-arp">
          <label className="pr-field">
            Spread
            <Select value={o.spread} options={SPREADS} onChange={(spread) => set({ spread })} title="Strum spread" />
          </label>
          <label className="pr-field">
            Direction
            <Select value={o.direction} options={STRUM_DIRECTIONS.map((d) => ({ value: d, label: d }))} onChange={(direction: StrumDirection) => set({ direction })} title="Strum direction" />
          </label>
          <label className="pr-field">
            Taper
            <Select value={o.taper} options={TAPERS.map((t) => ({ value: t, label: `${Math.round(t * 100)}%` }))} onChange={(taper) => set({ taper })} title="Strum taper" />
          </label>
          <button
            className="pr-btn"
            disabled={!chords}
            onClick={() => {
              apply([...notes], strumChords(notes, o));
              setOpen(false);
            }}
          >
            {chords ? "Strum" : "No chords to strum"}
          </button>
        </div>
      </Popover>
    </>
  );
}
