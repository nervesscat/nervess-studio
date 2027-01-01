// What the taste views last read, for as long as the page is open. The studio replays the whole log
// for each read, which takes seconds on a long one: a view opened again shows this until the new
// answer is there.

const kept = new Map<string, unknown>();

export const keptTaste = <T>(key: string): T | null => (kept.get(key) as T | undefined) ?? null;

export const keepTaste = (key: string, value: unknown): void => void kept.set(key, value);

/** The log, or a part of it, was deleted: nothing read from it before is shown again. */
export const dropKeptTaste = (): void => kept.clear();
