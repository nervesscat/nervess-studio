// Ghost notes: other clips' notes shown dimmed behind the edited clip, for context. From the
// clip's own track (its other clips), from every track, or from one chosen track (the bass
// under the kick, the chords under the lead), each drawn in its track's colour.

import type { Clip, Id, Note, Project } from "../../api/types";

/** Where ghosts come from: the clip's own track, all tracks, or one track by id. */
export type GhostSource = "track" | "all" | Id;

export interface GhostNote extends Note {
  /** The colour of the track it comes from. */
  color: string;
}

const FALLBACK = "#ffffff";

/**
 * Notes of the MIDI clips `source` picks that overlap `clip`, in its time (beats from its
 * start), never the clip's own. A note past its clip's end was silent there, so it is left out.
 */
export function ghostsFrom(project: Project, clip: Clip, source: GhostSource): GhostNote[] {
  const colors = new Map(project.tracks.map((t) => [t.id, t.color ?? FALLBACK]));
  const wanted = (track: Id) => (source === "track" ? track === clip.track : source === "all" ? true : track === source);
  const out: GhostNote[] = [];
  for (const c of project.clips) {
    if (c.id === clip.id || !wanted(c.track) || c.content.type !== "midi") continue;
    if (c.start >= clip.start + clip.length || c.start + c.length <= clip.start) continue;
    const offset = c.start - clip.start;
    const color = colors.get(c.track) ?? FALLBACK;
    for (const n of c.content.notes) {
      if (n.start >= c.length) continue;
      const start = n.start + offset;
      const length = Math.min(n.length, c.length - n.start);
      if (start + length <= 0 || start >= clip.length) continue;
      out.push({ ...n, start, length, color });
    }
  }
  return out;
}

/** The choices for the ghost source picker: own track, all, then each other track with MIDI clips. */
export function ghostSources(project: Project, clip: Clip): { value: string; label: string }[] {
  const withMidi = new Set(project.clips.filter((c) => c.content.type === "midi").map((c) => c.track));
  return [
    { value: "track", label: "This track" },
    { value: "all", label: "All tracks" },
    ...project.tracks.filter((t) => t.id !== clip.track && withMidi.has(t.id)).map((t) => ({ value: String(t.id), label: t.name })),
  ];
}

/** A picker value back to a source; a track that is gone falls back to the clip's own. */
export function parseGhostSource(value: string, project: Project): GhostSource {
  if (value === "track" || value === "all") return value;
  const id = Number(value);
  return project.tracks.some((t) => t.id === id) ? id : "track";
}

/** `#rrggbb` as `rgba(r,g,b,a)` (other colour forms: white). */
export function tint(color: string, alpha: number): string {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(color);
  const [r, g, b] = m ? [m[1], m[2], m[3]].map((h) => parseInt(h, 16)) : [255, 255, 255];
  return `rgba(${r},${g},${b},${alpha})`;
}
