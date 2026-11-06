// Bringing files in and out: MIDI import (file menu, drops) and downloads.

import { api } from "../api/client";
import { useStudio } from "../store";

export const isMidiFile = (f: File) => /\.(mid|midi|smf)$/i.test(f.name) || f.type === "audio/midi" || f.type === "audio/x-midi";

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
