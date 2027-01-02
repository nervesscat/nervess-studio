// Samples in the browser: dragging one onto the playlist, and placing one as an audio clip.

import { api } from "../../api/client";
import { browserApi } from "../../api/browser";
import type { Beats, SampleEntry, Track } from "../../api/types";
import { useStudio } from "../../store";

/** Drag type of a stored sample dragged from the browser. */
export const SAMPLE_TYPE = "application/x-nervess-sample";

export interface SamplePayload {
  path: string;
  name: string;
  seconds: number;
}

export function setSamplePayload(dt: DataTransfer, s: SamplePayload | SampleEntry) {
  dt.setData(SAMPLE_TYPE, JSON.stringify({ path: s.path, name: s.name, seconds: s.seconds } satisfies SamplePayload));
  dt.effectAllowed = "copy";
}

/** True while a browser sample is dragged over (types are readable during dragover; data is not). */
export const isSampleDrag = (dt: DataTransfer) => dt.types.includes(SAMPLE_TYPE);

export function readSamplePayload(dt: DataTransfer): SamplePayload | null {
  try {
    const p = JSON.parse(dt.getData(SAMPLE_TYPE));
    return typeof p?.path === "string" && typeof p?.name === "string" ? p : null;
  } catch {
    return null;
  }
}

/** True for a MIDI file's path. */
export const isMidiPath = (path: string) => /\.midi?$/i.test(path);

/**
 * Puts a sample on `track` if it is an audio track, else on a new audio track, at `at` beats.
 * A MIDI file (from the sample browser) becomes tracks with its notes at `at`.
 */
export async function placeSample(s: SamplePayload, at: Beats, track?: Track | null) {
  const st = useStudio.getState();
  if (isMidiPath(s.path)) {
    try {
      await browserApi.importMidiPath(s.path, at);
      st.note("midi_place", { file: s.name, at });
    } catch (e) {
      st.setError(`${s.name}: ${e instanceof Error ? e.message : e}`);
    }
    return;
  }
  const onTrack = track?.kind === "audio" ? track.id : undefined;
  try {
    const ext = /\.flac$/i.test(s.path) ? "flac" : "wav";
    const placed = await api.placeSample(s.path, { name: `${s.name}.${ext}`, start: at, ...(onTrack !== undefined ? { track: onTrack } : { add_track: true }) });
    // The new clip (and its track) selected, so it shows where the sample went.
    const ids = (placed.outcomes ?? []).flatMap((o) => o.created);
    const clip = ids.at(-1);
    if (clip !== undefined) st.select({ selectedTrack: onTrack ?? ids[0], selectedClips: [clip], selectedClip: clip });
    st.note("sample_place", { sample: s.name, seconds: s.seconds, track: onTrack ?? null, at });
  } catch (e) {
    st.setError(`${s.name}: ${e instanceof Error ? e.message : e}`);
  }
}

/** Seconds as m:ss.s for the list. */
export const formatSeconds = (s: number) => {
  const m = Math.floor(s / 60);
  const rest = s - m * 60;
  return m > 0 ? `${m}:${rest.toFixed(1).padStart(4, "0")}` : `${rest.toFixed(1)}s`;
};

/** Samples whose name has every word of the query (any order, any case). */
export function filterSamples(list: readonly SampleEntry[], query: string): SampleEntry[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return list.filter((s) => words.every((w) => s.name.toLowerCase().includes(w)));
}
