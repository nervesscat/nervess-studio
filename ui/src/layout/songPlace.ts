// Where you were in the song: the selection, the clip open in its editor and how far the playlist
// was scrolled. Kept for this tab when the page goes, and taken up again when it is loaded again.

import type { Id, Project } from "../api/types";
import { useStudio } from "../store";
import { projectKey } from "./workspaces";

const KEY = "nervess.place.v1";

export interface SongPlace {
  key: string;
  revision: number;
  selectedTrack: Id | null;
  selectedClip: Id | null;
  selectedClips: Id[];
  scroll: { scrollX: number; scrollY: number };
}

/** The place kept in this tab, when it is of this song: an unsaved one only if it was not begun again. */
export function placeIn(p: Project, kept: SongPlace | null): SongPlace | null {
  if (!kept || kept.key !== projectKey(p.file?.path)) return null;
  return p.file?.path || (p.revision ?? 0) >= kept.revision ? kept : null;
}

function read(): SongPlace | null {
  try {
    const v = JSON.parse(globalThis.sessionStorage?.getItem(KEY) ?? "null");
    return typeof v?.key === "string" && Array.isArray(v.selectedClips) && typeof v.scroll?.scrollX === "number" && typeof v.scroll?.scrollY === "number" ? v : null;
  } catch {
    return null;
  }
}

/** What the last page of this tab left, read once: this page writes its own when it goes. */
const left = read();
let scroll: SongPlace["scroll"] | null = null;

/** The playlist says where it stands. */
export function notePlaylistScroll(scrollX: number, scrollY: number) {
  scroll = { scrollX, scrollY };
}

/** How far the playlist was scrolled in this song: when it was last on screen, or when the page went. */
export const playlistScrollIn = (p: Project) => scroll ?? placeIn(p, left)?.scroll ?? null;

/** Takes up the selection the last page left in this song, and leaves one for the next. Returns the uninstall. */
export function installSongPlace(): () => void {
  const first = (p: Project) => {
    const at = placeIn(p, left);
    const s = useStudio.getState();
    if (!at || s.selectedTrack !== null || s.selectedClip !== null) return;
    const clips = new Set(p.clips.map((c) => c.id));
    const track = p.tracks.some((t) => t.id === at.selectedTrack) ? at.selectedTrack : null;
    const clip = at.selectedClip !== null && clips.has(at.selectedClip) ? at.selectedClip : null;
    if (track !== null || clip !== null) s.select({ selectedTrack: track, selectedClip: clip, selectedClips: at.selectedClips.filter((id) => clips.has(id)) });
  };
  const keep = () => {
    const { project, selectedTrack, selectedClip, selectedClips } = useStudio.getState();
    if (!project) return;
    const place: SongPlace = { key: projectKey(project.file?.path), revision: project.revision ?? 0, selectedTrack, selectedClip, selectedClips, scroll: scroll ?? { scrollX: 0, scrollY: 0 } };
    try {
      globalThis.sessionStorage?.setItem(KEY, JSON.stringify(place));
    } catch {
      // no storage: the next page starts at the song's beginning
    }
  };
  window.addEventListener("pagehide", keep);
  const now = useStudio.getState().project;
  if (now) first(now);
  const off = useStudio.subscribe((s, prev) => {
    if (s.project && !prev.project) first(s.project);
  });
  return () => {
    window.removeEventListener("pagehide", keep);
    off();
  };
}
