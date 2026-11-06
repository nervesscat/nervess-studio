import type { ActionEntry, Command, DeviceInfo, Project } from "./types";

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
