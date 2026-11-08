// The piano roll's arpeggiator: a button in the sub-bar and its settings, applied to the selected
// chords (or every chord) as one undo step.

import { useRef, useState } from "react";
import type { Command, Id, Note } from "../../api/types";
import { Popover, Select } from "../../components";
import { ARP_PATTERNS, arpeggiateChords, type ArpOptions, type ArpPattern } from "./arpeggio";
import { SNAPS } from "./geometry";

const RATES = SNAPS.filter((s) => s.beats > 0 && s.beats <= 1);
const GATES = [1, 0.9, 0.75, 0.5, 0.25];
const ACCENTS = [0, 0.1, 0.2, 0.3, 0.5];

/** Settings kept while the editor lives (across clips). */
let saved: ArpOptions = { pattern: "Up", rate: 0.25, gate: 0.9, octaves: 1, accent: 0 };

export interface ArpButtonProps {
  clip: Id;
  /** The notes it works on: the selection, or every note. */
  notes: readonly Note[];
  run: (...commands: Command[]) => Promise<number[][]>;
  onDone?: (created: Id[]) => void;
}

export function ArpButton({ clip, notes, run, onDone }: ArpButtonProps) {
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [o, setO] = useState<ArpOptions>(saved);
  const set = (p: Partial<ArpOptions>) => setO((x) => (saved = { ...x, ...p }));
  const edit = arpeggiateChords(notes, o);
  const chords = new Set(edit.remove).size > 0;

  const apply = async () => {
    if (!edit.add.length) return;
    const created = await run({ type: "remove_notes", clip, notes: edit.remove }, { type: "add_notes", clip, notes: edit.add });
    onDone?.(created[1] ?? []);
    setOpen(false);
  };

  return (
    <>
      <button ref={anchor} className="pr-btn" title="Arpeggiate the selected chords (or every chord)" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        Arp…
      </button>
      <Popover anchor={anchor} open={open} onClose={() => setOpen(false)} title="Arpeggiate">
        <div className="pr-arp">
          <label className="pr-field">
            Pattern
            <Select value={o.pattern} options={ARP_PATTERNS.map((p) => ({ value: p, label: p }))} onChange={(pattern: ArpPattern) => set({ pattern })} title="Arp pattern" />
          </label>
          <label className="pr-field">
            Rate
            <Select value={o.rate} options={RATES.map((s) => ({ value: s.beats, label: s.label }))} onChange={(rate) => set({ rate })} title="Arp rate" />
          </label>
          <label className="pr-field">
            Gate
            <Select value={o.gate} options={GATES.map((g) => ({ value: g, label: `${Math.round(g * 100)}%` }))} onChange={(gate) => set({ gate })} title="Arp gate" />
          </label>
          <label className="pr-field">
            Octaves
            <Select value={o.octaves} options={[1, 2, 3, 4].map((n) => ({ value: n, label: String(n) }))} onChange={(octaves) => set({ octaves })} title="Arp octaves" />
          </label>
          <label className="pr-field">
            Accent
            <Select value={o.accent ?? 0} options={ACCENTS.map((a) => ({ value: a, label: `${Math.round(a * 100)}%` }))} onChange={(accent) => set({ accent })} title="Arp accent" />
          </label>
          {o.pattern === "Random" && (
            <button className="pr-btn" title="Another random run" onClick={() => set({ seed: (o.seed ?? 1) + 1 })}>
              Reroll
            </button>
          )}
          <button className="pr-btn" disabled={!chords} onClick={() => void apply()}>
            {chords ? `Arpeggiate (${edit.add.length} notes)` : "No chords to arpeggiate"}
          </button>
        </div>
      </Popover>
    </>
  );
}
