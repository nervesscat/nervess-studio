import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { Device, Vst3Preset } from "../../api/types";

/** The picker's look: nothing when the plugin has no presets installed. */
export function Vst3PresetView({
  presets,
  value,
  busy,
  error,
  onPick,
}: {
  presets: Vst3Preset[];
  value: string;
  busy: boolean;
  error: string | null;
  onPick: (path: string) => void;
}) {
  if (presets.length === 0) return null;
  return (
    <label className="rack-vst3-preset" title={error ?? "Load a .vstpreset file installed for this plugin (one undo step)"}>
      <span>VST3 preset</span>
      <select value={value} disabled={busy} onChange={(e) => onPick(e.currentTarget.value)}>
        <option value="">Choose…</option>
        {presets.map((p) => (
          <option key={p.path} value={p.path}>
            {p.folder ? `${p.folder} / ${p.name}` : p.name}
          </option>
        ))}
      </select>
      {error && <span className="rack-plugin-crash-error">{error}</span>}
    </label>
  );
}

/** Lists the `.vstpreset` files installed for a hosted VST3 device and loads the one picked. */
export function Vst3PresetPicker({ device }: { device: Device }) {
  const [presets, setPresets] = useState<Vst3Preset[]>([]);
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.plugins
      .vst3Presets(device.id)
      .then((r) => setPresets(r.presets))
      .catch(() => {
        // Not a VST3 device, or the server is away: no picker.
      });
  }, [device.id]);
  return (
    <Vst3PresetView
      presets={presets}
      value={value}
      busy={busy}
      error={error}
      onPick={(path) => {
        if (!path) return;
        setBusy(true);
        setError(null);
        setValue(path);
        api.plugins
          .loadVst3Preset(device.id, path)
          .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
          .finally(() => setBusy(false));
      }}
    />
  );
}
