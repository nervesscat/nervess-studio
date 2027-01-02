import { useEffect, useState } from "react";
import type { ExportProgress, Exported, LoudnessReport } from "../../api/types";

const num = (v: number | null | undefined, unit: string, digits = 1) =>
  v === null || v === undefined || !Number.isFinite(v) ? "—" : `${v <= -150 ? "-inf" : v.toFixed(digits)} ${unit}`;
export const fmtLufs = (v: number | null | undefined) => num(v, "LUFS");
export const fmtDb = (v: number | null | undefined) => num(v, "dB");
const fmtSigned = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(1)} dB`;
export const fmtTime = (s: number) => `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, "0")}`;
export function fmtBytes(b: number) {
  if (b >= 1 << 30) return `${(b / (1 << 30)).toFixed(2)} GB`;
  if (b >= 1 << 20) return `${(b / (1 << 20)).toFixed(1)} MB`;
  if (b >= 1 << 10) return `${(b / (1 << 10)).toFixed(0)} KB`;
  return `${b} B`;
}

/** The running job: what it is doing, which file of how many, and how far along. */
export function ProgressView({ progress }: { progress: ExportProgress | null }) {
  const frac = Math.max(0, Math.min(1, progress?.fraction ?? 0));
  const pct = Math.round(frac * 100);
  return (
    <div className="exd-progress">
      <div className="exd-progress-line">
        <span className="exd-stage">{progress?.stage ? STAGES[progress.stage] ?? progress.stage : "Starting"}</span>
        {progress && progress.count > 0 && (
          <span className="exd-count mono">
            {Math.min(progress.index + 1, progress.count)}/{progress.count}
          </span>
        )}
        <span className="exd-file" title={progress?.file}>
          {progress?.file ?? ""}
        </span>
        <span className="exd-pct mono">{pct}%</span>
      </div>
      <div className="exd-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
        <div className="exd-bar-fill" style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}

/** Left of the curve, for the two numbers of its scale: on it, the line went through them. */
const AXIS = 24;

/** The short-term loudness, one point a second; silent seconds break the line. */
export function Sparkline({ values, target, width = 246, height = 57 }: { values: readonly (number | null)[]; target?: number | null; width?: number; height?: number }) {
  const real = values.filter((v): v is number => v !== null && Number.isFinite(v));
  if (real.length < 2) return <div className="exd-spark-empty">no short-term loudness</div>;
  let lo = Math.floor(Math.min(...real, target ?? Infinity)) - 1;
  let hi = Math.ceil(Math.max(...real, target ?? -Infinity)) + 1;
  lo = Math.max(lo, -60);
  if (hi - lo < 6) hi = lo + 6;
  const x = (i: number) => AXIS + (i / (values.length - 1)) * (width - AXIS);
  const y = (v: number) => height - ((Math.max(lo, Math.min(hi, v)) - lo) / (hi - lo)) * height;
  let d = "";
  let pen = false;
  values.forEach((v, i) => {
    if (v === null || !Number.isFinite(v)) {
      pen = false;
      return;
    }
    d += `${pen ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
    pen = true;
  });
  return (
    <svg className="exd-spark" width={width} height={height} viewBox={`0 0 ${width} ${height}`} aria-label="Short-term loudness">
      {target !== null && target !== undefined && (
        <line className="exd-spark-target" x1={AXIS} x2={width} y1={y(target)} y2={y(target)} />
      )}
      <path className="exd-spark-line" d={d} fill="none" />
      <text className="exd-spark-axis" x={AXIS - 5} y={8}>
        {hi}
      </text>
      <text className="exd-spark-axis" x={AXIS - 5} y={height - 1}>
        {lo}
      </text>
    </svg>
  );
}

/** The steps of a file's export (studio-export's `Progress::stage`), as the progress line names them. */
const STAGES: Record<string, string> = {
  render: "Rendering",
  resample: "Converting the sample rate",
  level: "Setting the level",
  measure: "Measuring loudness",
  encode: "Writing the file",
  done: "Done",
};

/** "WAV · 24-bit · 48 kHz · stereo", or a lossy file's bitrate in place of its depth. */
export function fileFacts(f: Pick<Exported, "format" | "bit_depth" | "bitrate_kbps" | "sample_rate" | "channels">): string {
  const depth = f.bitrate_kbps ? `${f.bitrate_kbps} kbps` : f.bit_depth === "32f" ? "32-bit float" : f.bit_depth ? `${f.bit_depth}-bit` : "";
  const channels = String(f.channels) === "1" ? "mono" : String(f.channels) === "2" ? "stereo" : String(f.channels);
  return [f.format.toUpperCase(), depth, `${f.sample_rate / 1000} kHz`, channels].filter(Boolean).join(" · ");
}

/** "Peak 0.1 dB over", from a verdict's "...; true peak 0.1 dB over -1 dBTP". */
const peakOver = (verdict: string): string => {
  const by = /true peak ([\d.]+ dB) over/.exec(verdict)?.[1];
  return by ? `Peak ${by} over` : "Peak too high";
};

/** A file with nothing to hear in it: a stem whose track plays nothing in the range, or is muted. */
export const isSilent = (r: LoudnessReport) => r.integrated_lufs === null && !(r.sample_peak_db > -60);

/** One file's loudness: the numbers, the short-term curve and how each platform would play it. */
export function LoudnessView({ report, target }: { report: LoudnessReport; target?: number | null }) {
  const stat = (label: string, value: string, hint: string, warn = false) => (
    <div className={`exd-stat${warn ? " warn" : ""}`} title={hint}>
      <span className="exd-stat-label">{label}</span>
      <span className="exd-stat-value mono">{value}</span>
    </div>
  );
  return (
    <div className="exd-loud">
      <div className="exd-loud-top">
        <div className="exd-stats">
          {stat("Integrated", fmtLufs(report.integrated_lufs), "How loud the whole song is (integrated loudness). Streaming services bring songs to about -14 LUFS")}
          {stat("Short-term max", fmtLufs(report.short_term_max_lufs), "The loudest three seconds (short-term loudness)")}
          {stat("Momentary max", fmtLufs(report.momentary_max_lufs), "The loudest 0.4 seconds (momentary loudness)")}
          {stat("Loudness range", num(report.lra, "LU"), "From the quiet parts to the loud ones (LRA). Small: even all through")}
          {stat("True peak", num(report.true_peak_db, "dBTP"), "The highest point of the sound as it is played back. Most services ask for -1 or lower", report.true_peak_db > -1)}
          {stat("Sample peak", fmtDb(report.sample_peak_db), "The highest value in the file. At 0 dB it clips", report.sample_peak_db >= 0)}
          {stat("Peak to loudness", num(report.plr_db, "dB"), "From the loudness to the highest peak (PLR). Small: squeezed by a limiter")}
        </div>
        <div className="exd-stat" title={`How loud the song is as it goes on, from start to end (short-term loudness, LUFS). Dashed: ${target == null ? "the whole song's loudness" : "the loudness you asked for"}`}>
          <span className="exd-stat-label">Loudness over time</span>
          <Sparkline values={report.short_term_lufs} target={target ?? report.integrated_lufs} />
        </div>
      </div>
      {report.platforms.length > 0 && (
        <table className="exd-platforms">
          <thead>
            <tr>
              <th>Platform</th>
              <th title="The loudness the platform brings songs to">Target</th>
              <th title="The highest true peak the platform asks for">Max peak</th>
              <th title="How much the platform turns the song up or down">Gain</th>
              <th>How it will play</th>
            </tr>
          </thead>
          <tbody>
            {report.platforms.map((p) => (
              <tr key={p.name} className={p.true_peak_over ? "over" : undefined}>
                <td>{p.name}</td>
                <td className="mono">{p.target_lufs.toFixed(0)} LUFS</td>
                <td className="mono">{p.max_true_peak_db.toFixed(1)} dBTP</td>
                <td className="mono">{fmtSigned(p.gain_db)}</td>
                <td>
                  {p.true_peak_over && (
                    <span className="exd-flag" title={`Its true peak is above the ${p.max_true_peak_db.toFixed(1)} dBTP this platform asks for. Lower it with Normalise, under Change options`}>
                      {peakOver(p.verdict)}
                    </span>
                  )}
                  {p.verdict.split("; true peak ")[0]}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

/** Puts the file's whole path on the clipboard, to open it in a player or attach it somewhere. */
function CopyPath({ path }: { path: string }) {
  const [said, setSaid] = useState("");
  useEffect(() => {
    if (!said) return;
    const t = setTimeout(() => setSaid(""), 1800);
    return () => clearTimeout(t);
  }, [said]);
  return (
    <button
      className="exd-copy"
      title={`Copy the file's path: ${path}`}
      onClick={() => {
        const copied = navigator.clipboard?.writeText(path) ?? Promise.reject();
        copied.then(() => setSaid("Copied"), () => setSaid("Could not copy"));
      }}
    >
      {said || "Copy path"}
    </button>
  );
}

/** What a finished job wrote: each file, and the loudness report of the one picked (the mix first). */
export function ResultView({ files, target }: { files: Exported[]; target?: number | null }) {
  const first = Math.max(0, files.findIndex((f) => f.track === null));
  const [pick, setPick] = useState(first);
  const file = files[pick] ?? files[0];
  // One file of the whole song is the mix; one for each section goes by the section's name.
  const sections = files.filter((f) => f.track === null).length > 1;
  if (!file) return <div className="exd-none">Nothing was written.</div>;
  return (
    <div className="exd-result">
      <div className="exd-files">
        {files.map((f, i) => (
          <button key={f.path} className={`exd-filerow${f === file ? " is-on" : ""}`} title={f.path} onClick={() => setPick(i)}>
            <span className="exd-fname">{f.track === null && !sections ? "Mix" : f.name}</span>
            <span className="exd-fpath">{f.path}</span>
            <span className="mono">{fmtTime(f.seconds)}</span>
            <span className="mono">{fmtBytes(f.bytes)}</span>
            {isSilent(f.loudness) ? (
              <span className="exd-silent" title="Nothing plays in this file: the track has no sound in the range, or is muted">
                Silent
              </span>
            ) : (
              <span className="mono">{fmtLufs(f.loudness.integrated_lufs)}</span>
            )}
          </button>
        ))}
      </div>
      <div className="exd-fileinfo">
        <span className="mono">
          {fileFacts(file)}
        </span>
        {Math.abs(file.gain_db) >= 0.05 && <span className="mono">gain {fmtSigned(file.gain_db)}</span>}
        {file.limited_db > 0.05 && <span className="mono warn">limited {file.limited_db.toFixed(1)} dB</span>}
        {file.short_of_target && <span className="warn">short of the loudness target (the ceiling stopped it)</span>}
        <CopyPath key={file.path} path={file.path} />
      </div>
      <LoudnessView report={file.loudness} target={target} />
    </div>
  );
}
