import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { BounceOptions, BounceResult } from "../../api/types";
import { fileSafe } from "../../lib/files";
import { useStudio } from "../../store";
import { Icon } from "../../components/Icon";
import { holdKeys } from "../../shortcuts";

type Range = "song" | "loop";
type What = "mix" | "stems" | "both";

const fmtDb = (db: number) => (db <= -150 ? "-inf" : `${db.toFixed(1)} dB`);
const fmtSec = (s: number) => `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, "0")}`;

/** "Export audio": bounce the mix and/or stems to WAV, then show what was written. */
export function ExportDialog() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const project = useStudio((s) => s.project);
  const [what, setWhat] = useState<What>("mix");
  const [range, setRange] = useState<Range>("song");
  const [rate, setRate] = useState(48000);
  const [depth, setDepth] = useState<"16" | "24" | "32f">("24");
  const [normalize, setNormalize] = useState<string>("off");
  const [tail, setTail] = useState(2);
  const [masterFx, setMasterFx] = useState(true);
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<BounceResult | null>(null);

  const loop = project?.loop_region ?? null;
  useEffect(() => {
    if (dialog !== "export") return;
    setResult(null);
    setError(null);
    setPath(`${fileSafe(project?.name ?? "")}.wav`);
    if (!loop) setRange("song");
    // Only when the dialog opens: later project changes must not reset the form.
  }, [dialog]);

  if (dialog !== "export") return null;
  const close = () => setDialog(null);

  const go = async () => {
    const opts: BounceOptions = {
      path: path.trim() || undefined,
      sample_rate: rate,
      bit_depth: depth,
      mix: what !== "stems",
      stems: what !== "mix",
      master_fx: masterFx,
      tail_seconds: tail,
      normalize_db: normalize === "off" ? null : Number(normalize),
      ...(range === "loop" && loop ? { from_beats: loop[0], to_beats: loop[1] } : {}),
    };
    setBusy(true);
    setError(null);
    try {
      setResult(await api.exportWav(opts));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const radio = <T extends string>(name: string, value: T, cur: T, set: (v: T) => void, label: string, disabled = false) => (
    <label className={`ex-radio${disabled ? " disabled" : ""}`}>
      <input type="radio" name={name} checked={cur === value} disabled={disabled} onChange={() => set(value)} />
      {label}
    </label>
  );

  return (
    <div className="overlay" onPointerDown={() => !busy && close()}>
      <div
        className="fd ex"
        role="dialog"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          holdKeys(e);
          if (e.key === "Escape" && !busy) close();
        }}
      >
        <div className="help-head">
          Export audio
          <button className="icon-btn" title="Close (Esc)" aria-label="Close" onClick={close} disabled={busy}>
            <Icon name="close" size={12} />
          </button>
        </div>
        <div className="fd-body ex-grid">
          <span className="ex-label">Render</span>
          <div className="ex-row">
            {radio("what", "mix", what, setWhat, "Mix")}
            {radio("what", "stems", what, setWhat, "Stems (one file per track)")}
            {radio("what", "both", what, setWhat, "Both")}
          </div>
          <span className="ex-label">Range</span>
          <div className="ex-row">
            {radio("range", "song", range, setRange, "Whole song + tail")}
            {radio("range", "loop", range, setRange, loop ? `Loop region (beats ${loop[0]}–${loop[1]})` : "Loop region (none set)", !loop)}
            {range === "song" && (
              <label className="ex-inline">
                tail
                <input type="number" min={0} max={60} step={0.5} value={tail} onChange={(e) => setTail(Number(e.target.value) || 0)} />s
              </label>
            )}
          </div>
          <span className="ex-label">Format</span>
          <div className="ex-row">
            <select value={rate} onChange={(e) => setRate(Number(e.target.value))}>
              {[44100, 48000, 88200, 96000].map((r) => (
                <option key={r} value={r}>
                  {r / 1000} kHz
                </option>
              ))}
            </select>
            <select value={depth} onChange={(e) => setDepth(e.target.value as typeof depth)}>
              <option value="16">16-bit (dithered)</option>
              <option value="24">24-bit</option>
              <option value="32f">32-bit float</option>
            </select>
            <label className="ex-inline">
              Normalise
              <select value={normalize} onChange={(e) => setNormalize(e.target.value)}>
                <option value="off">off</option>
                <option value="-0.1">to -0.1 dB</option>
                <option value="-1">to -1 dB</option>
                <option value="-3">to -3 dB</option>
              </select>
            </label>
          </div>
          {what !== "mix" && (
            <>
              <span className="ex-label">Stems</span>
              <label className="ex-row ex-inline">
                <input type="checkbox" checked={masterFx} onChange={(e) => setMasterFx(e.target.checked)} />
                through the master chain (stems sum to the mix)
              </label>
            </>
          )}
          <span className="ex-label">File</span>
          <div className="ex-row">
            <input className="ex-path" value={path} onChange={(e) => setPath(e.target.value)} placeholder="bounces/<project>.wav" />
          </div>
          <span />
          <div className="fd-dir">Relative paths go in the studio's projects folder; stems go in a folder next to the mix.</div>
          {error && (
            <>
              <span />
              <div className="fd-error">{error}</div>
            </>
          )}
        </div>
        {result && (
          <div className="ex-result">
            {result.files.map((f) => (
              <div key={f.path} className="ex-file" title={f.path}>
                <span className="fd-name">{f.track === null ? "Mix" : f.name}</span>
                <span className="fd-path">{f.path}</span>
                <span className="mono">{fmtSec(f.analysis.seconds)}</span>
                <span className="mono">peak {fmtDb(f.analysis.peak_db)}</span>
                <span className="mono">rms {fmtDb(f.analysis.rms_db)}</span>
                {f.analysis.clipped_samples > 0 && <span className="ex-clip">{f.analysis.clipped_samples} clipped</span>}
              </div>
            ))}
          </div>
        )}
        <div className="fd-foot">
          <button onClick={close} disabled={busy}>
            {result ? "Close" : "Cancel"}
          </button>
          <button className="on" disabled={busy || !project} onClick={() => void go()}>
            {busy ? "Rendering…" : result ? "Export again" : "Export"}
          </button>
        </div>
      </div>
    </div>
  );
}
