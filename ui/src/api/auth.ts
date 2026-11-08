// The studio's auth token, from the UI's side. A studio started with a token answers 401 until
// the browser has the `nervess_token` cookie, which it sets when a page is opened with
// `?token=` (then sends the browser on without it). Requests report a 401 here; the token
// prompt overlay listens and asks for the token.

type Listener = (needed: boolean) => void;

let needed = false;
const listeners = new Set<Listener>();

/** Whether the studio asked for a token this browser has not given yet. */
export function tokenNeeded(): boolean {
  return needed;
}

/** Called by the API client with every response's status. */
export function noteStatus(status: number): void {
  if (status === 401 && !needed) {
    needed = true;
    listeners.forEach((l) => l(true));
  }
}

/** Calls `l` when a token becomes needed. Returns an unsubscribe. */
export function onTokenNeeded(l: Listener): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** `href` with `token` set in its query (replacing one already there), keeping the rest. */
export function tokenUrl(token: string, href: string): string {
  const url = new URL(href);
  url.searchParams.set("token", token.trim());
  return url.toString();
}

/** For tests: back to "no token asked for". */
export function resetTokenNeeded(): void {
  needed = false;
}
