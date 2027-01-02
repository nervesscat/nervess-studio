import { sigAt } from "../../lib/meter";
import { beatsPerBar } from "../../lib/time";
import { api } from "../../api/client";
import type { Beats, IoStatus } from "../../api/types";
import { Select } from "../../components";
import { useStudio } from "../../store";

const st = useStudio.getState;
const call = (f: () => Promise<IoStatus>) => void st().ioCall(f);

/** Step sizes in beats, labelled as note values. */
export const STEPS: { value: Beats; label: string }[] = [
  { value: 1, label: "1/4" },
  { value: 0.5, label: "1/8" },
  { value: 1 / 3, label: "1/8T" },
  { value: 0.25, label: "1/16" },
  { value: 1 / 6, label: "1/16T" },
  { value: 0.125, label: "1/32" },
];

export const GATES: { value: number; label: string }[] = [
  { value: 1, label: "Legato" },
  { value: 0.75, label: "3/4" },
  { value: 0.5, label: "Staccato" },
  { value: 0.25, label: "Short" },
];

/** "bar.beat.sixteenth" of a cursor in beats, 4/4 counted from 1. */
export function cursorLabel(beats: Beats, beatsPerBar = 4): string {
  const sixteenths = Math.round(beats * 4);
  const bar = Math.floor(sixteenths / (beatsPerBar * 4)) + 1;
  const beat = Math.floor((sixteenths % (beatsPerBar * 4)) / 4) + 1;
  const six = (sixteenths % 4) + 1;
  return `${bar}.${beat}.${six}`;
}

/** Step input: play notes and chords while stopped; each lands in the selected MIDI clip. */
export function StepInputPanel({ io }: { io: IoStatus }) {
  const selected = useStudio((s) => s.selectedClip);
  const project = useStudio((s) => s.project);
  const step = io.step_input ?? null;
  const clip = project?.clips.find((c) => c.id === (step?.clip ?? selected));
  const midi = clip?.content.type === "midi";
  const bpb = project ? beatsPerBar(sigAt(project, clip?.start ?? 0)) : 4;
  return (
    <section className="io-col" data-testid="step-input">
      <div className="io-head">
        <span>Step input</span>
        <span className="tabbar-fill" />
        <button
          className={`io-btn${step ? " is-on" : ""}`}
          disabled={!step && !midi}
          title={step ? "Stop step input" : "Play notes and chords into the selected MIDI clip, one step at a time"}
          onClick={() => call(() => api.io.step({ clip: step ? null : (clip?.id ?? null) }))}
        >
          {step ? "Stop" : "Start"}
        </button>
      </div>
      <div className="io-grid">
        <span className="io-label">Clip</span>
        <span className="io-dim">{clip ? clip.name : "Select a MIDI clip"}</span>
        <span className="io-label">Step</span>
        <div className="io-inline">
          <Select<Beats> value={step?.step ?? 0.25} options={STEPS} width={64} disabled={!step} onChange={(v) => call(() => api.io.step({ clip: step!.clip, step: v }))} />
          <Select<number> value={step?.gate ?? 1} options={GATES} width={80} disabled={!step} onChange={(v) => call(() => api.io.step({ clip: step!.clip, gate: v }))} />
        </div>
        <span className="io-label">Cursor</span>
        <div className="io-inline">
          <span className="io-dim" data-testid="step-cursor">
            {step ? cursorLabel(step.cursor, bpb) : "—"}
          </span>
          <button className="io-btn" disabled={!step} title="Back a step" onClick={() => call(() => api.io.stepAdvance(-1))}>
            ◀
          </button>
          <button className="io-btn" disabled={!step} title="A rest: on a step" onClick={() => call(() => api.io.stepAdvance(1))}>
            Rest
          </button>
          <button className="io-btn" disabled={!step} title="Back to the clip's start" onClick={() => call(() => api.io.step({ clip: step!.clip, cursor: 0 }))}>
            ⏮
          </button>
        </div>
      </div>
    </section>
  );
}
