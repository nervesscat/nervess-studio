// The piano roll's settings that are still there tomorrow: the key a song is written in, the grid,
// what is shown and how notes are quantised. The tool in hand and the open lane start afresh.

/** Settings kept in this browser, with their defaults. */
export const KEPT = {
  snap: 0.25,
  root: 0,
  scale: "Chromatic",
  chord: "Note",
  ghosts: true,
  fold: false,
  ghostSource: "track",
  chords: true,
  follow: true,
  lock: false,
  qStrength: 1,
  qSwing: 0,
};
export type Kept = typeof KEPT;

const KEY = "nervess.pr.prefs";

/** What is stored, each value only if it has the type it should have. */
export function readKept(raw: string | null): Kept {
  let saved: Record<string, unknown> = {};
  try {
    saved = (JSON.parse(raw ?? "{}") ?? {}) as Record<string, unknown>;
  } catch {
    // Not ours, or damaged: the defaults.
  }
  const out: Record<string, unknown> = { ...KEPT };
  for (const [k, v] of Object.entries(KEPT)) if (typeof saved[k] === typeof v) out[k] = saved[k];
  // Ghosts from one track of another song would be ghosts of nothing.
  if (out.ghostSource !== "all") out.ghostSource = "track";
  return out as Kept;
}

export function loadKept(): Kept {
  try {
    return readKept(localStorage.getItem(KEY));
  } catch {
    return KEPT;
  }
}

export function saveKept(prefs: Kept) {
  try {
    localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(Object.keys(KEPT).map((k) => [k, prefs[k as keyof Kept]]))));
  } catch {
    // No storage: the settings last until the page is closed.
  }
}
