import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { OutputDevices } from "../../api/types";
import { deviceLabel } from "./format";

/**
 * The output device, chosen from the status bar: the machine's devices, the one playing marked.
 * Choosing one reopens the output on it (for this run; `config.toml` sets it at start).
 */
export function OutputDeviceSelect({ current }: { current: string | null }) {
  const [list, setList] = useState<OutputDevices | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Listed again whenever the device changes (a plugged-in device shows up on the next open).
  useEffect(() => {
    let alive = true;
    api.audioDevices().then(
      (d) => alive && setList(d),
      () => alive && setList(null),
    );
    return () => {
      alive = false;
    };
  }, [current]);

  if (!list || list.devices.length === 0) return null;

  const choose = (device: string | null) => {
    setBusy(true);
    api
      .useOutputDevice(device)
      .then(() => setError(null))
      .catch((e: Error) => setError(e.message))
      .finally(() => setBusy(false));
  };

  return (
    <select
      className="status-select"
      aria-label="Audio output device"
      title={error ? `Could not use that device: ${error}` : "Audio output device: plays on it from now on"}
      value={current ?? ""}
      disabled={busy}
      onChange={(e) => choose(e.target.value || null)}
    >
      {!current && <option value="">Choose a device</option>}
      {list.devices.map((d) => (
        <option key={d.name} value={d.name}>
          {deviceLabel(d)}
        </option>
      ))}
    </select>
  );
}
