import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { Device, Id, Project, RunningPlugin, SandboxChoice } from "../../api/types";
import { errorText, toast } from "../../overlays/toasts";
import { useStudio } from "../../store";
import { isHostedKind } from "./helpers";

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

/** "Test Sine crashed. Bass is silent until it is loaded again.", wherever the device is. */
export function crashNotice(project: Project, p: RunningPlugin): string | null {
  const on = project.tracks.find((t) => t.instrument?.id === p.device || t.bus.effects.some((d) => d.id === p.device));
  const device = on?.instrument?.id === p.device ? on.instrument : [...(on?.bus.effects ?? []), ...project.master.effects].find((d) => d.id === p.device);
  if (!device) return null;
  const what = `${device.name || "A plugin"} ${p.hung ? "stopped responding" : "crashed"}.`;
  return on && on.instrument?.id === p.device ? `${what} ${on.name} is silent until it is loaded again.` : `${what} ${on?.name ?? "The master"} plays without it until it is loaded again.`;
}

/** Says it when a plugin crashes, whatever panel is open: its track just went silent. */
export function useCrashNotice() {
  const hosted = useStudio((s) => !!s.project && usesPlugins(s.project));
  useEffect(() => {
    if (!hosted) return;
    const told = new Set<string>();
    return watch((running) => {
      const project = useStudio.getState().project;
      for (const p of project ? running.filter((r) => r.crashed && !told.has(`${r.device}:${r.pid}`)) : []) {
        told.add(`${p.device}:${p.pid}`);
        const text = crashNotice(project!, p);
        const reload = () => void api.plugins.reload(p.device).then(poll, (e: unknown) => toast(`It could not be loaded again: ${errorText(e)}`, "error"));
        if (text) toast(text, "error", { label: "Reload", run: reload });
      }
    });
  }, [hosted]);
}

const usesPlugins = (p: Project) =>
  p.master.effects.some((d) => isHostedKind(d.kind)) || p.tracks.some((t) => (!!t.instrument && isHostedKind(t.instrument.kind)) || t.bus.effects.some((d) => isHostedKind(d.kind)));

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

/** The switch's look, from what the server says: a plugin kind's own process, or none. */
export function SandboxSwitchView({
  on,
  locked,
  hostFound,
  busy,
  error,
  onChange,
}: {
  on: boolean;
  locked: boolean;
  hostFound: boolean;
  busy: boolean;
  error: string | null;
  onChange: (on: boolean) => void;
}) {
  const why = locked
    ? "Every plugin runs in its own process (NERVESS_STUDIO_PLUGIN_SANDBOX)."
    : !hostFound
      ? "No plugin host binary is installed, so a plugin cannot run in a process of its own."
      : "Run this plugin in a process of its own: if it crashes, the studio keeps running. Takes effect the next time the plugin loads.";
  return (
    <label className="rack-plugin-sandbox" title={error ?? why}>
      <input
        type="checkbox"
        checked={on}
        disabled={busy || locked || !hostFound}
        onChange={(e) => onChange(e.currentTarget.checked)}
      />
      <span>Own process</span>
      {error && <span className="rack-plugin-crash-error">{error}</span>}
    </label>
  );
}

/** Lets the user run one hosted plugin kind in a host process of its own (kept across sessions). */
export function PluginSandboxSwitch({ device }: { device: Device }) {
  const [choice, setChoice] = useState<SandboxChoice | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.plugins.sandbox().then(setChoice).catch(() => {
      // The server is away: the switch stays hidden until it answers.
    });
  }, []);
  if (!choice) return null;
  const on = choice.all || choice.kinds.includes(device.kind);
  return (
    <SandboxSwitchView
      on={on}
      locked={choice.all}
      hostFound={choice.host_found}
      busy={busy}
      error={error}
      onChange={(want) => {
        setBusy(true);
        setError(null);
        api.plugins
          .setSandbox(device.kind, want)
          .then((r) => setChoice({ ...choice, kinds: r.kinds }))
          .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
          .finally(() => setBusy(false));
      }}
    />
  );
}
