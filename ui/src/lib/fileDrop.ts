// Files dropped from the file manager anywhere in the window. The playlist places a drop where
// it lands; everywhere else (mixer, rack, an empty corner) the files are imported at the
// playhead instead (MIDI from the start of its bar, samples right at it, onto the selected
// track when that is an audio track), so a drop never goes to waste. Without this the webview
// would open a file dropped outside a drop target as a page and the studio would vanish from
// the window (WebKitGTK in the desktop app, and any browser tab).

import type { Track } from "../api/types";
import { transportNow, useStudio } from "../store";
import { importFiles, isFileDrag } from "./files";
import { beatsPerBar } from "./time";

export interface DropTarget {
  midiAt: number;
  audioAt: number;
  track: Track | null;
}

/** Where files dropped outside the playlist go: the playhead, on the selected track. */
export function playheadTarget(): DropTarget {
  const s = useStudio.getState();
  const at = Math.max(0, transportNow().position_beats);
  const bar = s.project ? beatsPerBar(s.project.time_signature) : 4;
  const track = s.project?.tracks.find((t) => t.id === s.selectedTrack) ?? null;
  return { midiAt: Math.floor(at / bar + 1e-9) * bar, audioAt: at, track };
}

const isProject = (f: File) => /\.nervess$/i.test(f.name);

/** Installs the window-wide drop fallback; returns the uninstall. */
export function installFileDrop(
  target: EventTarget = window,
  deps: {
    importFiles: (files: File[], where: DropTarget) => Promise<void>;
    where: () => DropTarget;
    setError: (message: string) => void;
  } = { importFiles, where: playheadTarget, setError: (m) => useStudio.getState().setError(m) },
): () => void {
  const onDragOver = (e: Event) => {
    const d = e as DragEvent;
    if (!d.dataTransfer || !isFileDrag(d.dataTransfer) || d.defaultPrevented) return;
    // Accepting the drag here is what stops the webview from navigating to the file.
    d.preventDefault();
    d.dataTransfer.dropEffect = "copy";
  };
  const onDrop = (e: Event) => {
    const d = e as DragEvent;
    const files = d.dataTransfer ? [...d.dataTransfer.files] : [];
    // A panel that took the drop (the playlist, a sampler) prevented the default already.
    if (files.length === 0 || d.defaultPrevented) return;
    d.preventDefault();
    const projects = files.filter(isProject);
    if (projects.length > 0) {
      deps.setError(`${projects[0].name}: open projects with File › Open (or double-click them in the file manager)`);
    }
    const rest = files.filter((f) => !isProject(f));
    if (rest.length > 0) void deps.importFiles(rest, deps.where());
  };
  target.addEventListener("dragover", onDragOver);
  target.addEventListener("drop", onDrop);
  return () => {
    target.removeEventListener("dragover", onDragOver);
    target.removeEventListener("drop", onDrop);
  };
}
