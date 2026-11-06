// Fuzzy matching for the command palette. Pure.

/**
 * How well `query` matches `text` as a subsequence (higher is better), or -1 when it does not.
 * Letters at word starts and runs of consecutive letters score more; shorter texts win ties.
 */
export function fuzzyScore(query: string, text: string): number {
  const q = query.toLowerCase().replace(/\s+/g, "");
  if (!q) return 0;
  const t = text.toLowerCase();
  let score = 0;
  let ti = 0;
  let run = 0;
  for (const ch of q) {
    const at = t.indexOf(ch, ti);
    if (at < 0) return -1;
    const wordStart = at === 0 || /[\s:/(\-_.]/.test(t[at - 1]);
    run = at === ti ? run + 1 : 0;
    score += 1 + (wordStart ? 6 : 0) + run * 3 - Math.min(3, at - ti) * 0.5;
    ti = at + 1;
  }
  return score - t.length * 0.01;
}

/** The items that match, best first. */
export function fuzzyFilter<T>(items: readonly T[], query: string, text: (t: T) => string, limit = 50): T[] {
  if (!query.trim()) return items.slice(0, limit);
  return items
    .map((it) => ({ it, s: fuzzyScore(query, text(it)) }))
    .filter((x) => x.s >= 0)
    .sort((a, b) => b.s - a.s)
    .slice(0, limit)
    .map((x) => x.it);
}
