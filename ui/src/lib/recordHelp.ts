// What stands between the record button and a recording, and the button that clears it: a track
// to record on, or an input to hear.

import type { Id, IoStatus, Project } from "../api/types";

export interface RecordHelp {
  text: string;
  label: string;
  /** Arm this track and start, or go and choose an input. */
  fix: { arm: Id } | { input: true };
}

/** Why a recording cannot start, or null when nothing is missing. */
export function recordHelp(project: Project | null, selected: Id | null, io: Pick<IoStatus, "audio_input">): RecordHelp | null {
  const tracks = project?.tracks.filter((t) => t.kind === "instrument" || t.kind === "audio") ?? [];
  const armed = tracks.filter((t) => t.armed);
  if (!armed.length) {
    const t = tracks.find((x) => x.id === selected) ?? (tracks.length === 1 ? tracks[0] : undefined);
    return t ? { text: "No track is armed for recording.", label: `Arm ${t.name} and record`, fix: { arm: t.id } } : null;
  }
  if (!io.audio_input && armed.every((t) => t.kind === "audio")) return { text: "No audio input is chosen to record from.", label: "Choose an input", fix: { input: true } };
  return null;
}
