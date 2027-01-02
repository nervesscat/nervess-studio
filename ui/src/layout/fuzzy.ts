// Fuzzy matching for the command palette. Pure.

const starts = (t: string, i: number) => i === 0 || /[\s:/(\-_.]/.test(t[i - 1]);
const typed = (query: string) => query.trim().toLowerCase().replace(/\s+/g, " ");

/**
 * How well `query` matches `text` as a subsequence (higher is better), or -1 when it does not.
 * Letters at word starts and runs of consecutive letters score more; the query as one
 * unbroken piece of the text scores more again, most at its start, then at a word's, so "tempo +1"
 * finds "Tempo +1 BPM" before "Tempo +0.1 BPM". Shorter texts win ties.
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
    const wordStart = starts(t, at);
    run = at === ti ? run + 1 : 0;
    score += 1 + (wordStart ? 6 : 0) + run * 3 - Math.min(3, at - ti) * 0.5;
    ti = at + 1;
  }
  const piece = t.indexOf(typed(query));
  if (piece >= 0) score += 10 + (piece === 0 ? 5 : starts(t, piece) ? 4 : 0);
  return score - t.length * 0.01;
}

/**
 * Whether `text` has what was typed as a person would mean it: in one piece ("mix" in "Remix"), or
 * in pieces that each begin a word ("add del", "pr" for "Piano roll"). Letters strewn over the text
 * are no match: "fade" is not in "Tape Echo: Dub Echo".
 */
export function saysIt(query: string, text: string): boolean {
  const q = query.toLowerCase().replace(/\s+/g, "");
  const t = text.toLowerCase();
  if (t.includes(typed(query))) return true;
  const from = (qi: number, ti: number): boolean => {
    if (qi === q.length) return true;
    for (let i = ti; i < t.length; i++) {
      if (t[i] !== q[qi] || !starts(t, i)) continue;
      // The longest run from this word start first, then shorter ones.
      let n = 1;
      while (qi + n < q.length && t[i + n] === q[qi + n]) n++;
      for (; n > 0; n--) if (from(qi + n, i + n)) return true;
    }
    return false;
  };
  return from(0, 0);
}

/** The items that match, best first; strewn letters count only when nothing says it better. */
export function fuzzyFilter<T>(items: readonly T[], query: string, text: (t: T) => string, limit = 50): T[] {
  if (!query.trim()) return items.slice(0, limit);
  const all = items.map((it) => ({ it, s: fuzzyScore(query, text(it)) })).filter((x) => x.s >= 0);
  const meant = all.filter((x) => saysIt(query, text(x.it)));
  return (meant.length ? meant : all)
    .sort((a, b) => b.s - a.s)
    .slice(0, limit)
    .map((x) => x.it);
}
