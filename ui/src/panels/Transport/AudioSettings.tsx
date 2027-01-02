import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AudioDevices, AudioInfo } from "../../api/types";
import { useStudio } from "../../store";
import { bufferMs, buffersFor, deviceFor, formFrom, hostLabel, ratesFor, requestFor, type AudioForm } from "./audioSettings";
import { DialogClose } from "../../components";
import { errorText } from "../../overlays/toasts";
import { Loading } from "../../components/Loading";

/** File > Audio settings (or right-click the CPU meter): the audio API, output device, sample
 * rate and buffer size. Applying reopens the output (keeping the position and playback); with
 * "Remember" the choice is written to the config file for the next start. */
export function AudioSettingsDialog() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const [devices, setDevices] = useState<AudioDevices | null>(null);
  const [form, setForm] = useState<AudioForm | null>(null);
  const [now, setNow] = useState<AudioInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (dialog !== "audio") return;
    setError(null);
    api.audioDevices().then(
      (d) => {
        setDevices(d);
        setForm(formFrom(d));
      },
      (e) => setError(errorText(e)),
    );
    api.audio().then(setNow, () => {});
  }, [dialog]);

  if (dialog !== "audio") return null;
  const close = () => setDialog(null);

  // Another API's devices are listed without switching to it.
  const pickHost = (host: string) => {
    if (!form) return;
    setForm({ ...form, host, device: "" });
    api.audioDevices(host || undefined).then(setDevices, (e) => setError(errorText(e)));
  };

  const apply = async () => {
    if (!form) return;
    setBusy(true);
    setError(null);
    try {
      const info = await api.setAudioOutput(requestFor(form));
      setNow(info);
      useStudio.getState().note("audio_settings", requestFor(form));
      if (info.device === null && info.fallback) setError(`No device opened: ${info.fallback}`);
      else close();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const detail = devices && form ? deviceFor(devices.details, form.device) : undefined;
  const rate = form?.sample_rate || detail?.default_sample_rate || now?.sample_rate || 48000;
  return (
    <div className="overlay" onPointerDown={close}>
      <div
        className="fd as-dialog"
        role="dialog"
        aria-label="Audio settings"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <div className="help-head">
          Audio settings
          <DialogClose onClose={close} />
        </div>
        <div className="fd-body as-body">
          {now && (
            <div className="muted as-now">
              Now: {now.device ? `${now.device}${now.host ? ` via ${now.host.toUpperCase()}` : ""}, ${now.sample_rate} Hz` : "silent clock"}
              {now.block_frames > 0 && `, ${now.block_frames} frames (${bufferMs(now.block_frames, now.sample_rate)})`}
            </div>
          )}
          {!devices || !form ? (
            !error && <Loading />
          ) : (
            <>
              <label className="as-row">
                <span className="ex-label">Audio API</span>
                <select value={form.host} onChange={(e) => pickHost(e.target.value)}>
                  <option value="">Default</option>
                  {devices.hosts.map((h) => (
                    <option key={h.id} value={h.id} disabled={!h.available}>
                      {hostLabel(h)}
                    </option>
                  ))}
                </select>
              </label>
              <label className="as-row">
                <span className="ex-label">Output</span>
                <select value={form.device} onChange={(e) => setForm({ ...form, device: e.target.value })}>
                  <option value="">Default device</option>
                  {devices.details.map((d) => (
                    <option key={d.name} value={d.name}>
                      {d.name}
                      {d.default ? " (default)" : ""}
                    </option>
                  ))}
                </select>
              </label>
              <label className="as-row">
                <span className="ex-label">Sample rate</span>
                <select value={form.sample_rate} onChange={(e) => setForm({ ...form, sample_rate: Number(e.target.value) })}>
                  <option value={0}>Device default{detail?.default_sample_rate ? ` (${detail.default_sample_rate} Hz)` : ""}</option>
                  {ratesFor(detail).map((r) => (
                    <option key={r} value={r}>
                      {r} Hz
                    </option>
                  ))}
                </select>
              </label>
              <label className="as-row">
                <span className="ex-label">Buffer</span>
                <select value={form.buffer_size} onChange={(e) => setForm({ ...form, buffer_size: Number(e.target.value) })}>
                  <option value={0}>Device default</option>
                  {buffersFor(detail).map((b) => (
                    <option key={b} value={b}>
                      {b} frames ({bufferMs(b, rate)})
                    </option>
                  ))}
                </select>
              </label>
              <div className="muted as-hint">
                Smaller buffers play sooner but drop out more on a busy machine. On a PipeWire desktop, JACK / PipeWire-JACK gives
                the lowest latency.
              </div>
              <label className="ex-inline">
                <input type="checkbox" checked={form.remember} onChange={(e) => setForm({ ...form, remember: e.target.checked })} />
                Remember for the next start
              </label>
            </>
          )}
          {error && <div className="fd-error">{error}</div>}
        </div>
        <div className="fd-foot">
          <button onClick={close}>Cancel</button>
          <button className="on" disabled={busy || !form} onClick={() => void apply()}>
            {busy ? "Opening…" : "Apply"}
          </button>
        </div>
      </div>
    </div>
  );
}
