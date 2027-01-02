// The palette's recently used entries, newest first, kept in localStorage so the actions a
// person reaches for come first when the palette opens.

export const RECENT_KEY = "nervess.palette.recent.v1";
export const MAX_RECENT = 8;

/** `id` moved to the front, without duplicates, capped. Pure. */
export function pushRecent(list: readonly string[], id: string, max = MAX_RECENT): string[] {
  return [id, ...list.filter((x) => x !== id)].slice(0, max);
}

/**
 * The entries in palette order for an empty query: the recently used ones that still exist
 * first (newest first), then the rest as they were. Pure.
 */
export function withRecentFirst<T extends { id: string }>(items: readonly T[], recent: readonly string[]): T[] {
  const byId = new Map(items.map((it) => [it.id, it]));
  const first = recent.map((id) => byId.get(id)).filter((x): x is T => !!x);
  const taken = new Set(first.map((x) => x.id));
  return [...first, ...items.filter((x) => !taken.has(x.id))];
}

/** What most people come for, in the order of making a song: first while nothing was used yet. */
export const USUAL = [
  "Play / stop",
  "Record / stop recording",
  "Add track: Instrument",
  "Add track: Audio",
  "New clip at the playhead (on the selected track)",
  "Ask the agent…",
  "Undo",
  "Undo history",
  "Save project",
  "Export…",
  "Keyboard map",
  "Preferences…",
];

/** The usual entries first, then the rest as they were. Pure. */
export function withUsualFirst<T extends { label: string }>(items: readonly T[]): T[] {
  const first = USUAL.flatMap((l) => items.find((x) => x.label === l) ?? []);
  const taken = new Set(first);
  return [...first, ...items.filter((x) => !taken.has(x))];
}

export function loadRecent(): string[] {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string").slice(0, MAX_RECENT) : [];
  } catch {
    return [];
  }
}

export function recordRecent(id: string) {
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(pushRecent(loadRecent(), id)));
  } catch {
    // Storage blocked: the palette just keeps its usual order.
  }
}
