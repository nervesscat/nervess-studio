import type { ActionEntry } from "../../api/types";

/**
 * Everything the text filter looks at for one entry: its described line, who did it, through
 * what, and the raw command type or event name ("set_param", "play"), also with spaces ("set param").
 */
export function haystack(e: ActionEntry, line: string): string {
  const type = e.command?.type ?? e.what ?? "";
  return [line, e.actor.name, e.source, type, type.replace(/[_.-]+/g, " "), e.action].join("\n").toLowerCase();
}

/** Case-insensitive; every whitespace-separated word of the query must appear somewhere. */
export function matchesQuery(hay: string, query: string): boolean {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return words.every((w) => hay.includes(w));
}

/** The entries behind the shown rows (folded repeats included), oldest first. */
export const shownEntries = (rows: readonly { entries: readonly ActionEntry[] }[]): ActionEntry[] =>
  rows.flatMap((r) => r.entries).sort((a, b) => a.seq - b.seq);

/** A JSON export of the shown entries, with the filter that picked them. */
export function toJson(entries: readonly ActionEntry[], filter: { actor: string; kinds: Iterable<string>; text: string }, now = Date.now()): string {
  const doc = {
    exported_at_ms: now,
    filter: { actor: filter.actor, kinds: [...filter.kinds].sort(), text: filter.text.trim() },
    count: entries.length,
    entries,
  };
  return JSON.stringify(doc, null, 2) + "\n";
}
