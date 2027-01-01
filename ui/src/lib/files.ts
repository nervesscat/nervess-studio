// Bringing files in and out: MIDI, audio and DAWproject import (file menu, drops) and downloads.

import { api } from "../api/client";
import type { DawProjectImportResult, MidiImportResult, Project, Track } from "../api/types";
import { toast } from "../overlays/toasts";
import { useStudio } from "../store";

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

export const isMidiFile = (f: File) => /\.(mid|midi|smf)$/i.test(f.name) || f.type === "audio/midi" || f.type === "audio/x-midi";

export const isAudioFile = (f: File) => /\.(wav|wave)$/i.test(f.name) || /^audio\/(x-)?wav/.test(f.type);

export const isDawProjectFile = (f: File) => /\.dawproject$/i.test(f.name);

/** Other DAWs' projects the studio reads besides DAWproject (FL Studio, Ableton Live, REAPER), and MusicXML scores. */
export const isOtherProjectFile = (f: File) => /\.(flp|als|rpp|musicxml|mxl)$/i.test(f.name);

/** Imports an FL Studio project at `at` beats (into an empty project: the whole song). */
export async function importOtherProject(f: File, at = 0): Promise<boolean> {
  const st = useStudio.getState();
  try {
    const r = await api.importProject(f, { at, name: f.name });
    st.note("project_import", { file: f.name, format: r.format, at, tracks: r.tracks, clips: r.clips, warnings: r.warnings.length });
    if (r.warnings.length) st.setError(dawProjectSummary(f.name, r));
    else toast(dawProjectSummary(f.name, r), "success");
    return true;
  } catch (e) {
    st.setError(`${f.name}: ${e instanceof Error ? e.message : e}`);
    return false;
  }
}

/** One line on a DAWproject import: what came in, and what did not. */
export function dawProjectSummary(file: string, r: DawProjectImportResult): string {
  const from = r.application ? ` from ${r.application}` : "";
  const counts = `${r.tracks} track${r.tracks === 1 ? "" : "s"}, ${r.clips} clip${r.clips === 1 ? "" : "s"}`;
  const left = r.warnings.length ? ` Not brought over: ${r.warnings.join("; ")}` : "";
  return `${file}${from}: ${counts}.${left}`;
}

/** Imports a DAWproject at `at` beats (into an empty project: the whole song). One undo step. */
export async function importDawProject(f: File, at = 0): Promise<DawProjectImportResult | null> {
  const st = useStudio.getState();
  try {
    const r = await api.importDawProject(f, { at, name: f.name.replace(/\.dawproject$/i, "") });
    st.note("dawproject_import", { file: f.name, at, tracks: r.tracks, clips: r.clips, warnings: r.warnings.length });
    // The warnings matter (a plugin left out, automation dropped): show them.
    if (r.warnings.length) st.setError(dawProjectSummary(f.name, r));
    else toast(dawProjectSummary(f.name, r), "success");
    return r;
  } catch (e) {
    st.setError(`${f.name}: ${e instanceof Error ? e.message : e}`);
    return null;
  }
}

/** One line on a MIDI import; with the file's tempo when the song plays at another. */
export function midiSummary(file: string, r: MidiImportResult, song: Pick<Project, "tempo_bpm" | "tracks"> | null): string {
  const own = r.file_tempo_bpm ? Math.round(r.file_tempo_bpm * 10) / 10 : undefined;
  const other = song && song.tracks.length > 0 && own !== undefined && Math.abs(own - song.tempo_bpm) >= 0.1;
  return `${file}: ${plural(r.tracks, "track")}, ${plural(r.notes, "note")}.${other ? ` Written at ${own} BPM, it plays at the song's ${Math.round(song.tempo_bpm * 10) / 10}.` : ""}`;
}

/** Selects the first clip that `before` did not have, so what came in is in sight and open. */
async function showImported(before: ReadonlySet<number>): Promise<void> {
  const now = await api.project().catch(() => null);
  const clip = now?.clips.find((c) => !before.has(c.id));
  if (clip) useStudio.getState().select({ selectedClips: [clip.id], selectedClip: clip.id, selectedTrack: clip.track });
}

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
      const song = useStudio.getState().project;
      const r = await api.importMidi(f, { at });
      toast(midiSummary(f.name, r, song), "success");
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
  const before = new Set(st.project?.clips.map((c) => c.id));
  for (const f of files) {
    if (isMidiFile(f)) {
      await importMidiFiles([f], where.midiAt);
      continue;
    }
    if (isDawProjectFile(f)) {
      await importDawProject(f, where.midiAt);
      continue;
    }
    if (isOtherProjectFile(f)) {
      await importOtherProject(f, where.midiAt);
      continue;
    }
    if (!isAudioFile(f)) {
      st.setError(`${f.name}: import MIDI (.mid), WAV (.wav), DAWproject (.dawproject), FL Studio (.flp), Ableton Live (.als), REAPER (.rpp) or MusicXML (.musicxml) files`);
      continue;
    }
    try {
      const onTrack = where.track?.kind === "audio" ? where.track.id : undefined;
      const r = await api.importAudio(f, {
        name: f.name,
        start: where.audioAt,
        ...(onTrack !== undefined ? { track: onTrack } : { add_track: true }),
      });
      toast(`Imported ${f.name}`, "success");
      st.note("audio_import", { file: f.name, seconds: r.seconds, track: onTrack ?? null, at: where.audioAt });
    } catch (e) {
      st.setError(`${f.name}: ${e instanceof Error ? e.message : e}`);
    }
  }
  await showImported(before);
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
