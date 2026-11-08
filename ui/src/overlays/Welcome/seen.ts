// Whether the first-run welcome has been dismissed (one flag in localStorage, per browser), and a
// tiny signal so the Help menu can show it again. Storage may be missing or throw (private mode,
// tests): then the welcome counts as unseen and dismissing it lasts for this page only.

export const WELCOME_KEY = "nervess.welcome.seen";

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const storage = (): Store | undefined => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
};

let seenThisPage = false;

/** Has the welcome been dismissed before? */
export function hasSeenWelcome(store: Store | undefined = storage()): boolean {
  if (seenThisPage) return true;
  try {
    return store?.getItem(WELCOME_KEY) === "1";
  } catch {
    return false;
  }
}

/** Remembers that the welcome was dismissed. */
export function markWelcomeSeen(store: Store | undefined = storage()): void {
  seenThisPage = true;
  try {
    store?.setItem(WELCOME_KEY, "1");
  } catch {
    /* no storage: remembered for this page only */
  }
}

/** Forgets the dismissal, so the next start shows the welcome again (tests, Help). */
export function resetWelcome(store: Store | undefined = storage()): void {
  seenThisPage = false;
  try {
    store?.removeItem(WELCOME_KEY);
  } catch {
    /* ignore */
  }
}

const listeners = new Set<() => void>();

/** Help → Show welcome screen again. */
export function showWelcome(): void {
  for (const f of listeners) f();
}

/** Called whenever someone asks for the welcome; returns the unsubscribe. */
export function onShowWelcome(f: () => void): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}
