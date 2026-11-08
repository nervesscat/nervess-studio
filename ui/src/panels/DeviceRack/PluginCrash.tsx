import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { Device, Id, RunningPlugin } from "../../api/types";

/** How often the rack asks which plugins are running, while it shows any. */
const POLL_MS = 2000;

/** One poll shared by every card that shows a hosted plugin. */
let latest: RunningPlugin[] = [];
const listeners = new Set<(p: RunningPlugin[]) => void>();
let timer: ReturnType<typeof setInterval> | null = null;

function poll() {
  api.plugins
    .running()
    .then((r) => {
      latest = r.running;
      listeners.forEach((l) => l(latest));
    })
    .catch(() => {
      // The server is away (reconnecting): keep what was known.
    });
}

function watch(listener: (p: RunningPlugin[]) => void): () => void {
  listeners.add(listener);
  if (!timer) {
    poll();
    timer = setInterval(poll, POLL_MS);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer) {
      clearInterval(timer);
      timer = null;
    }
  };
}

/** The running instance of a device, if it is one. */
export function runningOf(plugins: RunningPlugin[], device: Id): RunningPlugin | undefined {
  return plugins.find((p) => p.device === device);
}

export function crashText(p: RunningPlugin): string {
  return p.hung ? "Plugin stopped responding" : "Plugin crashed";
}

/** The strip itself: nothing unless the plugin's host crashed or hung. */
export function PluginCrashNotice({
  plugin,
  reloading,
  error,
  onReload,
}: {
  plugin: RunningPlugin | undefined;
  reloading: boolean;
  error: string | null;
  onReload: () => void;
}) {
  if (!plugin?.crashed) return null;
  return (
    <div className="rack-plugin-crash" role="alert">
      <span className="rack-plugin-crash-text" title="Its host process ended and the studio kept running. Until it is reloaded an effect passes its input through and an instrument is silent.">
        {crashText(plugin)}
      </span>
      <button className="rack-btn" disabled={reloading} onClick={onReload} title="Start the plugin again with its last settings">
        {reloading ? "Reloading…" : "Reload"}
      </button>
      {error && <span className="rack-plugin-crash-error">{error}</span>}
    </div>
  );
}

/** Shows when a hosted plugin's host process crashed, with a button to reload it. */
export function PluginCrashStrip({ device }: { device: Device }) {
  const [plugins, setPlugins] = useState<RunningPlugin[]>(latest);
  const [reloading, setReloading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => watch(setPlugins), []);
  const reload = () => {
    setReloading(true);
    setError(null);
    api.plugins
      .reload(device.id)
      .then(() => poll())
      .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
      .finally(() => setReloading(false));
  };
  return <PluginCrashNotice plugin={runningOf(plugins, device.id)} reloading={reloading} error={error} onReload={reload} />;
}
