import type { Project, Template } from "../../api/types";

const KEY = "nervess.startPage";

/** Whether the start page opens by itself when the studio starts on an empty project. */
export function startPageEnabled(): boolean {
  // Not under browser automation (the e2e suite drives a blank studio).
  if (globalThis.navigator?.webdriver) return false;
  try {
    return globalThis.localStorage?.getItem(KEY) !== "off";
  } catch {
    return true;
  }
}

export function setStartPageEnabled(on: boolean) {
  try {
    globalThis.localStorage?.setItem(KEY, on ? "on" : "off");
  } catch {
    /* private mode: the choice lasts this session */
  }
}

/** A project the studio opened with and nobody has touched: untitled and empty. */
export function isBlank(p: Project | null): boolean {
  return !!p && !p.file?.path && p.tracks.length === 0 && p.clips.length === 0;
}

/** Templates by genre, genres in first-seen order; the user's own unsorted ones under "Yours". */
export function byGenre(templates: Template[]): [string, Template[]][] {
  const groups = new Map<string, Template[]>();
  for (const t of templates) {
    const g = t.genre || (t.builtin ? "Other" : "Yours");
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g)!.push(t);
  }
  return [...groups.entries()];
}

/** "Today 14:05", "Yesterday", "3 days ago", or the date. */
export function ago(at: number, now = Date.now() / 1000): string {
  const days = Math.floor(now / 86400) - Math.floor(at / 86400);
  const d = new Date(at * 1000);
  if (days <= 0) return `Today ${d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
  if (days === 1) return "Yesterday";
  if (days < 7) return `${days} days ago`;
  return d.toLocaleDateString(undefined, { dateStyle: "medium" });
}
