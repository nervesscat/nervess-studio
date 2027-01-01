// The piano roll's step input: with it on, notes played on a MIDI keyboard (WS `midi_in`) or the
// computer keys land at the cursor one step long, keys held together as a chord, and the cursor moves on. Each step
// is one command (one undo step); a step past the clip's end grows the clip to whole bars.

import { useEffect, useRef, useState } from "react";
import { onMidiIn } from "../../api/client";
import type { Clip, Command, MidiInEvent, NoteSpec } from "../../api/types";
import { Select, Toggle } from "../../components";
import { onPlayedKey } from "../../lib/keyboardPiano";
import { SNAPS } from "./geometry";
import { grownLength, stepBack, stepKeyDown, stepKeyUp, stepRest, stepStart, type StepResult, type StepState } from "./stepInput";

const GATES = [1, 0.9, 0.75, 0.5, 0.25] as const;
const STEPS = SNAPS.filter((s) => s.beats > 0 && s.beats <= 4);

export interface StepInputProps {
  clip: Clip;
  /** Beats per bar. */
  bar: number;
  /** The roll's grid, the default step. */
  grid: number;
  cursor: number;
  setCursor: (beat: number) => void;
  run: (...commands: Command[]) => Promise<number[][]>;
  /** The notes a step added (to select them). */
  onAdded?: (ids: number[]) => void;
}

/** The toolbar's step-input toggle and, while on, its step length, gate and rest / back. */
export function StepInput(p: StepInputProps) {
  const [on, setOn] = useState(false);
  const [step, setStep] = useState<number | null>(null);
  const [gate, setGate] = useState(1);
  const length = step ?? (p.grid > 0 && p.grid <= 4 ? p.grid : 0.25);
  const state = useRef<StepState>(stepStart(p.cursor));
  // The latest props for the socket listener, which lives as long as step input is on.
  const latest = useRef({ ...p, length, gate });
  latest.current = { ...p, length, gate };

  const commit = (r: StepResult) => {
    state.current = r.state;
    const { clip, bar, run, setCursor, onAdded } = latest.current;
    setCursor(r.state.cursor);
    if (!r.commit.length) return;
    const end = Math.max(...r.commit.map((n: NoteSpec) => n.start + n.length));
    const grown = grownLength(clip.length, end, bar);
    const cmds: Command[] = [];
    if (grown !== clip.length) cmds.push({ type: "resize_clip", clip: clip.id, length: grown });
    cmds.push({ type: "add_notes", clip: clip.id, notes: r.commit });
    void run(...cmds).then((created) => {
      const ids = created[created.length - 1];
      if (ids?.length) onAdded?.(ids);
    });
  };

  // Start from wherever the cursor was put while nothing is held.
  useEffect(() => {
    if (state.current.held.size === 0 && state.current.chord.length === 0) state.current = stepStart(p.cursor);
  }, [p.cursor]);

  useEffect(() => {
    if (!on) return;
    state.current = stepStart(latest.current.cursor);
    const key = (pitch: number, velocity: number) => {
      const { length, gate } = latest.current;
      if (velocity > 0) state.current = stepKeyDown(state.current, pitch, velocity, length, gate).state;
      else commit(stepKeyUp(state.current, pitch, length));
    };
    const offs = [
      onMidiIn((e: MidiInEvent) => {
        if (e.kind === "note_on" || e.kind === "note_off") key(e.number, e.kind === "note_on" ? e.value / 127 : 0);
      }),
      onPlayedKey((k) => key(k.pitch, k.on ? k.velocity : 0)),
    ];
    return () => offs.forEach((off) => off());
  }, [on]);

  return (
    <span className="pr-step" data-testid="pianoroll-step" data-on={on}>
      <Toggle on={on} onChange={setOn} label="Step" wide title="Step input: notes from a MIDI keyboard, or the computer keys (⌨ in the transport bar), go in at the cursor, one step each" />
      {on && (
        <>
          <Select
            value={length}
            options={STEPS.map((s) => ({ value: s.beats, label: s.label }))}
            onChange={(v) => setStep(v)}
            title="Step length"
          />
          <Select value={gate} options={GATES.map((g) => ({ value: g, label: `${Math.round(g * 100)}%` }))} onChange={setGate} title="Gate: how much of the step a note sounds" />
          <button className="pr-btn" title="Rest: move the cursor one step on" onClick={() => commit(stepRest(state.current, length))}>
            Rest
          </button>
          <button
            className="pr-btn"
            title="Back one step"
            onClick={() => {
              state.current = stepBack(state.current, length);
              p.setCursor(state.current.cursor);
            }}
          >
            Back
          </button>
        </>
      )}
    </span>
  );
}
