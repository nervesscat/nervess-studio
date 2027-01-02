// An agent (or another window) can put another song in the place of the open one. The person at this
// window did not ask for it: say who did, and where their unsaved changes are.

import { api } from "../api/client";
import type { ActionEntry, Project } from "../api/types";
import { anotherSong } from "../layout/songView";
import { openingHere } from "../lib/openedHere";
import { useStudio } from "../store";
import { toast } from "./toasts";

/** Who opened the song that is open now, by the log (oldest first); null when the studio itself started with it. */
export function openedBy(entries: readonly ActionEntry[]): string | null {
  const e = [...entries].reverse().find((x) => x.action === "event" && (x.what === "project_loaded" || x.what === "session_start"));
  if (e?.what !== "project_loaded") return null;
  return e.actor.kind === "agent" ? e.actor.name : "Another window";
}

/** What to tell of `next` in the place of `prev`. */
export function replacedText(who: string, prev: Project, next: Project): string {
  const did = next.tracks.length || next.file?.path ? `opened “${next.name}”` : "started a new song";
  return prev.file?.dirty ? `${who} ${did}. Your unsaved changes to “${prev.name}” are kept.` : `${who} ${did}.`;
}

export function installSongReplaced(): () => void {
  return useStudio.subscribe((s, before) => {
    const [prev, next] = [before.project, s.project];
    if (!prev || !next || prev === next || openingHere() || !anotherSong(prev, next)) return;
    void api.actions(50).then(
      (log) => {
        const who = openedBy(log);
        if (!who) return;
        const dirty = !!prev.file?.dirty;
        toast(replacedText(who, prev, next), "info", dirty ? { label: "Unsaved work…", run: () => useStudio.getState().setDialog("unsaved") } : undefined, dirty);
      },
      () => {},
    );
  });
}
