import type { UnsavedItem, UnsavedWork } from "../../api/types";

/** Whether to ask "recover unsaved work?" as the studio opens: only after a crash, and only
 * when the crash left something to recover. */
export function shouldAskToRecover(u: UnsavedWork | null): boolean {
  return !!u && u.crashed !== null && u.items.length > 0;
}

/** "3 tracks, 12 clips". */
export function contents(i: UnsavedItem): string {
  const n = (k: number, one: string) => `${k} ${one}${k === 1 ? "" : "s"}`;
  return `${n(i.tracks, "track")}, ${n(i.clips, "clip")}`;
}

/** How much newer than its file the autosave is, in words; for a never-saved project, says so. */
export function newerBy(i: UnsavedItem): string {
  if (i.source === null) return "never saved";
  if (i.saved_at === null) return "its file is missing";
  const secs = Math.max(0, i.at - i.saved_at);
  if (secs < 60) return `${secs} s newer than the file`;
  if (secs < 3600) return `${Math.round(secs / 60)} min newer than the file`;
  if (secs < 86400) return `${Math.round(secs / 3600)} h newer than the file`;
  return `${Math.round(secs / 86400)} days newer than the file`;
}

/** Minutes from seconds for the settings field, and back (at least one second). */
export const toMinutes = (secs: number) => Math.round((secs / 60) * 10) / 10;
export const fromMinutes = (min: number) => Math.max(1, Math.round(min * 60));
