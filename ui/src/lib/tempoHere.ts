// The tempo and time signature playing at the playhead. A song can change either on the way: the
// transport's fields then show and set the one in force there, not the song's first.

import { useEffect, useState } from "react";
import type { Beats, Command, Project } from "../api/types";
import { onFrame } from "../components/ticker";
import { currentBeat, useStudio } from "../store";
import type { TimeSig } from "./time";

export interface Here {
  bpm: number;
  /** Where that tempo starts (0: the song's own). */
  bpmFrom: Beats;
  sig: TimeSig;
  sigFrom: Beats;
}

type Song = Pick<Project, "tempo_bpm" | "time_signature" | "tempo_changes" | "meter_changes">;

const inForce = <T extends { beat: Beats }>(changes: readonly T[] | undefined, beat: Beats): T | undefined =>
  (changes ?? []).reduce<T | undefined>((a, c) => (c.beat <= beat + 1e-6 && (!a || c.beat >= a.beat) ? c : a), undefined);

export function tempoAt(p: Song, beat: Beats): Here {
  const t = inForce(p.tempo_changes, beat);
  const m = inForce(p.meter_changes, beat);
  return {
    bpm: t?.bpm ?? p.tempo_bpm,
    bpmFrom: t?.beat ?? 0,
    sig: m ? [m.numerator, m.denominator] : p.time_signature,
    sigFrom: m?.beat ?? 0,
  };
}

/** Sets the tempo that starts at `from`. */
export const tempoCommand = (bpm: number, from: Beats): Command => (from > 0 ? { type: "add_tempo_change", beat: from, bpm } : { type: "set_tempo", bpm });
/** Sets the time signature that starts at `from`. */
export const meterCommand = ([numerator, denominator]: TimeSig, from: Beats): Command =>
  from > 0 ? { type: "add_meter_change", beat: from, numerator, denominator } : { type: "set_time_signature", numerator, denominator };

/** The tempo and meter at the playhead, following it; renders again only when one of them changes. */
export function useTempoHere(): Here {
  const project = useStudio((s) => s.project);
  const [, again] = useState(0);
  const changes = !!project && (!!project.tempo_changes?.length || !!project.meter_changes?.length);
  useEffect(() => {
    if (!changes) return;
    let last = "";
    return onFrame(() => {
      const s = useStudio.getState();
      if (!s.project) return false;
      const h = tempoAt(s.project, currentBeat());
      const key = `${h.bpmFrom}/${h.sigFrom}`;
      if (key !== last) {
        last = key;
        again((n) => n + 1);
      }
      return s.transport.playing ? undefined : false;
    });
  }, [changes]);
  if (!project) return { bpm: 120, bpmFrom: 0, sig: [4, 4], sigFrom: 0 };
  return tempoAt(project, changes ? currentBeat() : 0);
}
