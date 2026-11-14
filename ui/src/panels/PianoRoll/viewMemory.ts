import type { Clip } from "../../api/types";

/**
 * A clip's key in the editors' view memory. Clip ids restart in each project, so the project's
 * name and the clip's span are part of it: another project's zoom is not applied to a clip that
 * happens to share an id.
 */
export function savedViewKey(project: string, clip: Clip): string {
  return [project, clip.id, clip.start, clip.length].join("\u0000");
}
