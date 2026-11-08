import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { Device, Vst3Preset } from "../../api/types";

/** The picker's look. Nothing when the plugin has no presets installed and cannot save one. */
export function Vst3PresetView({
  presets,
  value,
  busy,
  error,
  saveName,
  onSaveName,
  onPick,
  onSave,
}: {
  presets: Vst3Preset[];
  value: string;
  busy: boolean;
  error: string | null;
  saveName: string;
  onSaveName: (name: string) => void;
  onPick: (path: string) => void;
  onSave: () => void;
}) {
  const title = error ?? "Load a .vstpreset file installed for this plugin (one undo step)";
  return (
    <span className="rack-vst3-preset">
      {presets.length > 0 && (
        <label title={title}>
          <span>VST3 preset</span>
          <select value={value} disabled={busy} onChange={(e) => onPick(e.currentTarget.value)}>
            <option value="">Choose…</option>
            {presets.map((p) => (
              <option key={p.path} value={p.path}>
                {p.folder ? `${p.folder} / ${p.name}` : p.name}
              </option>
            ))}
          </select>
        </label>
      )}
      <label title="Save the plugin's current state as a .vstpreset in your preset folder for it">
        <input
          type="text"
          placeholder="Save as…"
          aria-label="Name for the VST3 preset to save"
          value={saveName}
          disabled={busy}
          onChange={(e) => onSaveName(e.currentTarget.value)}
        />
      </label>
      <button className="rack-btn" disabled={busy || saveName.trim() === ""} onClick={onSave}>
        Save
      </button>
      {error && <span className="rack-plugin-crash-error">{error}</span>}
    </span>
  );
}

/** Lists the `.vstpreset` files installed for a hosted VST3 device, loads the one picked and saves its state. */
export function Vst3PresetPicker({ device }: { device: Device }) {
  const [presets, setPresets] = useState<Vst3Preset[]>([]);
  const [value, setValue] = useState("");
  const [saveName, setSaveName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const failed = (e: unknown) => setError(e instanceof Error ? e.message : String(e));
  const list = () =>
    api.plugins
      .vst3Presets(device.id)
      .then((r) => setPresets(r.presets))
      .catch(() => {
        // Not a VST3 device, or the server is away: no presets to offer.
      });
  useEffect(() => {
    void list();
  }, [device.id]);
  return (
    <Vst3PresetView
      presets={presets}
      value={value}
      busy={busy}
      error={error}
      saveName={saveName}
      onSaveName={setSaveName}
      onPick={(path) => {
        if (!path) return;
        setBusy(true);
        setError(null);
        setValue(path);
        api.plugins
          .loadVst3Preset(device.id, path)
          .catch(failed)
          .finally(() => setBusy(false));
      }}
      onSave={() => {
        const name = saveName.trim();
        if (!name) return;
        setBusy(true);
        setError(null);
        api.plugins
          .saveVst3Preset(device.id, name)
          .then(() => {
            setSaveName("");
            return list();
          })
          .catch(failed)
          .finally(() => setBusy(false));
      }}
    />
  );
}
