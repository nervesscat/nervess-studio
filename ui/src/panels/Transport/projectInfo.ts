import type { ProjectInfo, SetProjectInfoCommand } from "../../api/types";

export const EMPTY_INFO: ProjectInfo = { artist: "", genre: "", key: "", notes: "", tags: [] };

/** "lofi, rain , ,Chill" → ["lofi", "rain", "Chill"]: trimmed, blanks and repeats dropped. */
export function parseTags(text: string): string[] {
  const out: string[] = [];
  for (const t of text.split(",").map((s) => s.trim())) {
    if (t && !out.some((o) => o.toLowerCase() === t.toLowerCase())) out.push(t);
  }
  return out;
}

/** The command that turns `before` into `after`, with only the fields that changed; null when
 * nothing did. */
export function infoCommand(before: ProjectInfo, after: ProjectInfo): SetProjectInfoCommand | null {
  const c: SetProjectInfoCommand = { type: "set_project_info" };
  for (const k of ["artist", "genre", "key", "notes"] as const) {
    if (after[k].trim() !== before[k].trim()) c[k] = after[k];
  }
  if (after.tags.join("\u0000") !== before.tags.join("\u0000")) c.tags = after.tags;
  return Object.keys(c).length > 1 ? c : null;
}
