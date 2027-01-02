// The sample browser's endpoints (`/api/browser/*`, studio-server `routes/browser.rs`).

import { plainError, request } from "../lib/errors";
import type { BrowserEntry, BrowserPlace, BrowserQuery, BrowserStatus, BrowserThumb } from "./types";

const fetch = request;

async function json<T>(res: Response): Promise<T> {
  const text = await res.text();
  let body: unknown = null;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    body = text;
  }
  if (!res.ok) throw new Error(plainError((body as { error?: string } | null)?.error ?? `HTTP ${res.status}`));
  return body as T;
}

const post = (url: string, body: unknown) =>
  fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });

/** The query string for a search (tags comma-separated; empty values left out). */
export function searchParams(q: BrowserQuery): URLSearchParams {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(q)) {
    if (v === undefined || v === null || v === "" || v === false) continue;
    if (Array.isArray(v)) {
      if (v.length) p.set(k, v.join(","));
    } else p.set(k, String(v));
  }
  return p;
}

export const browserApi = {
  status: () => fetch("/api/browser/status").then((r) => json<BrowserStatus>(r)),
  places: () => fetch("/api/browser/places").then((r) => json<BrowserPlace[]>(r)),
  addPlace: (path: string, name?: string) => post("/api/browser/places", { path, name }).then((r) => json<BrowserPlace>(r)),
  removePlace: (name: string) => post("/api/browser/places/remove", { name }).then((r) => json<unknown>(r)),
  search: (q: BrowserQuery) => fetch(`/api/browser/search?${searchParams(q)}`).then((r) => json<{ total: number; entries: BrowserEntry[] }>(r)),
  tags: () => fetch("/api/browser/tags").then((r) => json<{ tag: string; count: number }[]>(r)),
  favourite: (path: string, on: boolean) => post("/api/browser/favourite", { path, on }).then((r) => json<unknown>(r)),
  /** Replaces a file's own tags; answers them as stored (lowercase, no duplicates). */
  setUserTags: (path: string, tags: string[]) => post("/api/browser/user-tags", { path, tags }).then((r) => json<{ user_tags: string[] }>(r)),
  similar: (path: string, limit = 50) =>
    fetch(`/api/browser/similar?${new URLSearchParams({ path, limit: String(limit) })}`).then((r) => json<{ total: number; entries: BrowserEntry[] }>(r)),
  recent: () => fetch("/api/browser/recent").then((r) => json<BrowserEntry[]>(r)),
  touchRecent: (path: string) => post("/api/browser/recent", { path }).then((r) => json<unknown>(r)),
  thumb: (path: string, buckets = 48) =>
    fetch(`/api/browser/thumb?${new URLSearchParams({ path, buckets: String(buckets) })}`).then((r) => json<BrowserThumb>(r)),
  /** The file as WAV (FLAC decoded), for previews. */
  audioUrl: (path: string) => `/api/browser/audio?${new URLSearchParams({ path })}`,
  /** Imports a MIDI file by path as tracks at `at` beats (one undo step). */
  importMidiPath: (path: string, at: number) => post("/api/import/midi", { path, at }).then((r) => json<unknown>(r)),
  rescan: () => post("/api/browser/rescan", {}).then((r) => json<unknown>(r)),
};
