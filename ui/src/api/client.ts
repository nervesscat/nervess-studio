import type { ActionEntry, Command, DeviceInfo, MeterFrame, Project } from "./types";

async function json<T>(res: Response): Promise<T> {
  const body = await res.json();
  if (!res.ok) throw new Error(body?.error ?? res.statusText);
  return body as T;
}

const post = (url: string, body?: unknown) =>
  fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body ?? {}),
  });

export const api = {
  project: () => fetch("/api/project").then((r) => json<Project>(r)),
  /** Runs commands as one undo step. */
  execute: (commands: Command[]) =>
    post("/api/commands", { commands }).then((r) => json<{ outcomes: { created: number[] }[] }>(r)),
  undo: () => post("/api/undo").then((r) => json<{ undone: boolean }>(r)),
  redo: () => post("/api/redo").then((r) => json<{ redone: boolean }>(r)),
  devices: () => fetch("/api/devices").then((r) => json<DeviceInfo[]>(r)),
  actions: (limit = 200) => fetch(`/api/actions?limit=${limit}`).then((r) => json<ActionEntry[]>(r)),
};

/**
 * The latest meter frame from the socket. Meters update ~30 times a second, so they bypass React
 * state: meter widgets read this from `requestAnimationFrame`. `at` is `performance.now()` of the
 * frame; treat a frame older than ~300 ms as silence.
 */
export const meters: { latest: MeterFrame | null; at: number } = { latest: null, at: 0 };

/** Live project updates: calls `onProject` on connect and after every change, reconnecting. */
export function subscribe(onProject: (p: Project) => void): () => void {
  let ws: WebSocket | null = null;
  let closed = false;
  const connect = () => {
    const proto = location.protocol === "https:" ? "wss" : "ws";
    ws = new WebSocket(`${proto}://${location.host}/ws`);
    ws.onmessage = (e) => {
      const msg = JSON.parse(e.data);
      if (msg.type === "project") onProject(msg.project);
      else if (msg.type === "meters") {
        meters.latest = { tracks: msg.tracks ?? {}, master: msg.master ?? [0, 0] };
        meters.at = performance.now();
      }
    };
    ws.onclose = () => {
      if (!closed) setTimeout(connect, 1000);
    };
  };
  connect();
  return () => {
    closed = true;
    ws?.close();
  };
}
