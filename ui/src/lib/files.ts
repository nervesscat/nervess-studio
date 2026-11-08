// Bringing files in and out: MIDI and audio import (file menu, drops) and downloads.

import { api } from "../api/client";
import type { Track } from "../api/types";
import { useStudio } from "../store";

export const isMidiFile = (f: File) => /\.(mid|midi|smf)$/i.test(f.name) || f.type === "audio/midi" || f.type === "audio/x-midi";

export const isAudioFile = (f: File) => /\.(wav|wave)$/i.test(f.name) || /^audio\/(x-)?wav/.test(f.type);

/** True while files from the desktop are dragged over (their names are not readable yet). */
export const isFileDrag = (dt: DataTransfer) => dt.types.includes("Files");

/** Imports MIDI files one after the other at `at` beats (each one undo step); reports errors. */
export async function importMidiFiles(files: Iterable<File>, at = 0): Promise<number> {
  const st = useStudio.getState();
  let tracks = 0;
  for (const f of files) {
    if (!isMidiFile(f)) {
      st.setError(`${f.name}: only MIDI files (.mid) can be imported here`);
      continue;
    }
    try {
      const r = await api.importMidi(f, { at });
      tracks += r.tracks;
      st.note("midi_import", { file: f.name, at, tracks: r.tracks, notes: r.notes });
    } catch (e) {
      st.setError(`${f.name}: ${e instanceof Error ? e.message : e}`);
    }
  }
  return tracks;
}

/**
 * Imports dropped or picked files: MIDI files as new tracks at `midiAt`, WAV samples as audio
 * clips at `audioAt` on `track` when it is an audio track, else each on a new audio track.
 */
export async function importFiles(
  files: Iterable<File>,
  where: { midiAt: number; audioAt: number; track?: Track | null },
): Promise<void> {
  const st = useStudio.getState();
  for (const f of files) {
    if (isMidiFile(f)) {
      await importMidiFiles([f], where.midiAt);
      continue;
    }
    if (!isAudioFile(f)) {
      st.setError(`${f.name}: import MIDI (.mid) or WAV (.wav) files`);
      continue;
    }
    try {
      const onTrack = where.track?.kind === "audio" ? where.track.id : undefined;
      const r = await api.importAudio(f, {
        name: f.name,
        start: where.audioAt,
        ...(onTrack !== undefined ? { track: onTrack } : { add_track: true }),
      });
      st.note("audio_import", { file: f.name, seconds: r.seconds, track: onTrack ?? null, at: where.audioAt });
    } catch (e) {
      st.setError(`${f.name}: ${e instanceof Error ? e.message : e}`);
    }
  }
}

/** Saves a blob through the browser's download. */
export function download(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** A file name from a project name: "My song!" → "My song". */
export const fileSafe = (name: string) => name.replace(/[\\/:*?"<>|]+/g, "").trim() || "Untitled";
