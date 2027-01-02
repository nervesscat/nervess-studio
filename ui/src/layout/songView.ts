// What is folded and unfolded in a song, kept with that song: the folded groups and the tracks whose
// automation shows. Both are lists of track ids, which mean other tracks in another song.

import { api } from "../api/client";
import type { Id, Project } from "../api/types";
import { dropSongState } from "../lib/anotherSong";
import { useExportJob } from "../panels/Export/job";
import { useStudio } from "../store";
import { MAX_PROJECTS, projectKey } from "./workspaces";

const KEY = "nervess.songview.v1";

export interface SongView {
  collapsedGroups: Id[];
  automationOpen: Id[];
}
const NONE: SongView = { collapsedGroups: [], automationOpen: [] };

/** `revision`: how far the song was edited then, to tell an unsaved one from the next (they share a key). */
type Stored = ({ key: string; revision?: number } & SongView)[];

function readAll(): Stored {
  try {
    const v: unknown = JSON.parse(globalThis.localStorage?.getItem(KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((e) => typeof e?.key === "string" && Array.isArray(e.collapsedGroups) && Array.isArray(e.automationOpen)) : [];
  } catch {
    return [];
  }
}

function save(key: string, { collapsedGroups, automationOpen }: SongView, revision = 0) {
  try {
    const rest = readAll().filter((e) => e.key !== key);
    globalThis.localStorage?.setItem(KEY, JSON.stringify([{ key, revision, collapsedGroups, automationOpen }, ...rest].slice(0, MAX_PROJECTS)));
  } catch {
    // no storage (tests, private mode): it lasts until the page reloads
  }
}

/**
 * Whether `next` is another song than `prev`, not the same one edited or saved under a name:
 * another file with other tracks, or a new unsaved one (its undo history starts again).
 */
export function anotherSong(prev: Project, next: Project): boolean {
  const [a, b] = [prev.file?.path ?? null, next.file?.path ?? null];
  if (a !== b) return prev.tracks !== next.tracks;
  const [from, to] = [prev.file?.opened_at_ms, next.file?.opened_at_ms];
  if (b === null && from !== undefined && to !== undefined) return from !== to;
  // An older studio does not say when it was opened. An unsaved one after an unsaved one: nothing to undo or redo in it yet, and other tracks.
  return b === null && !next.can_undo && !next.can_redo && (!!prev.can_undo || !!prev.can_redo || prev.tracks !== next.tracks);
}

/** Keeps each song's folded groups and open automation, and brings them back with it. Returns the uninstall. */
export function installSongView(): () => void {
  const show = (v: SongView) => {
    const { ui, setUi } = useStudio.getState();
    if (String(ui.collapsedGroups) !== String(v.collapsedGroups) || String(ui.automationOpen) !== String(v.automationOpen)) setUi({ collapsedGroups: v.collapsedGroups, automationOpen: v.automationOpen });
  };
  const keyOf = (p: Project) => projectKey(p.file?.path);
  const first = (p: Project) => {
    const all = readAll();
    // Nothing kept yet: what was open before songs had their own stays.
    if (!all.length) return;
    const kept = all.find((e) => e.key === keyOf(p));
    const same = kept && (p.file?.path || (p.revision ?? 0) >= (kept.revision ?? 0));
    const here = new Set(p.tracks.map((t) => t.id));
    show(same ? { collapsedGroups: kept.collapsedGroups.filter((id) => here.has(id)), automationOpen: kept.automationOpen.filter((id) => here.has(id)) } : NONE);
  };
  const now = useStudio.getState().project;
  if (now) first(now);
  return useStudio.subscribe((s, prev) => {
    if (!s.project) return;
    if (s.project !== prev.project) {
      if (!prev.project) return first(s.project);
      if (anotherSong(prev.project, s.project)) {
        const key = keyOf(s.project);
        // The loudness measured so far was the other song's.
        void api.resetLoudness().catch(() => undefined);
        // What was exported was the other song (one still being written goes on).
        useExportJob.getState().reset();
        // So was the last loop, and what is kept by the ids of its devices.
        useStudio.setState({ lastLoop: s.project.loop_region ?? null });
        dropSongState();
        // The selection is ids too.
        s.select({ selectedTrack: null, selectedClip: null, selectedClips: [], selectedDevice: null });
        return show((s.project.file?.path && readAll().find((e) => e.key === key)) || NONE);
      }
      // Saved under a name: the same view, kept for the new file.
      if (keyOf(prev.project) !== keyOf(s.project)) save(keyOf(s.project), s.ui, s.project.revision);
    }
    if (s.ui.collapsedGroups !== prev.ui.collapsedGroups || s.ui.automationOpen !== prev.ui.automationOpen) save(keyOf(s.project), s.ui, s.project.revision);
  });
}
