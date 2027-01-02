import { useEffect, useMemo, useState, type ReactNode } from "react";
import { api } from "../../api/client";
import type { ExportBitDepth, ExportFormat, ExportPreset } from "../../api/types";
import { useStudio } from "../../store";
import { useExportJob } from "./job";
import {
  folderOf,
  intoFolder,
  applyPreset,
  buildRequest,
  defaultStems,
  fitToFormats,
  formatById,
  isrcOk,
  loadOptions,
  songOf,
  LUFS_PRESETS,
  problem,
  SAMPLE_RATES,
  saveOptions,
  selectionSpan,
  showsDither,
  stemRows,
  type ExportOptions,
  type MetaFields,
} from "./options";
import { ProgressView, ResultView } from "./Report";
import "./export.css";
import { FolderBrowser } from "../Transport/FolderBrowser";
import { DialogClose } from "../../components";
import { formatPositionIn, meterRuns, parsePositionIn } from "../../lib/meter";
import { holdKeys } from "../../shortcuts";

const DEPTH_LABEL: Record<ExportBitDepth, string> = { "16": "16-bit", "24": "24-bit", "32f": "32-bit float" };

/** File → Export… (Ctrl+Shift+E): the mix and/or stems in any format the studio writes, with loudness. */
export function ExportDialog() {
  const open = useStudio((s) => s.dialog === "export");
  if (!open) return null;
  return <ExportDialogBody />;
}

/** The dialog itself (mounted while it is open). */
export function ExportDialogBody() {
  const setDialog = useStudio((s) => s.setDialog);
  const project = useStudio((s) => s.project);
  const job = useExportJob();
  const [formats, setFormats] = useState<ExportFormat[]>([]);
  const [formatsError, setFormatsError] = useState<string | null>(null);
  // No presets (an older studio, or the endpoint is down): the picker does not show.
  const [presets, setPresets] = useState<ExportPreset[]>([]);
  const [o, setO] = useState<ExportOptions>(() => {
    const s = useStudio.getState();
    const base = loadOptions(songOf(s.project));
    const span = selectionSpan(s.project, s.selectedClips);
    return {
      ...base,
      range: base.range === "loop" && !s.project?.loop_region ? "song" : base.range,
      ...(span ? { fromBeats: span[0], toBeats: span[1] } : {}),
      meta: { ...base.meta, title: s.project?.name ?? "" },
    };
  });
  const [moreTags, setMoreTags] = useState(false);
  /** The folder being browsed for the file ("" while the studio is asked for its own); null when closed. */
  const [folder, setFolder] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);

  useEffect(() => {
    api.export.formats().then(
      (f) => {
        setFormats(f);
        setO((cur) => fitToFormats(cur, f));
      },
      (e) => setFormatsError(e instanceof Error ? e.message : String(e)),
    );
    api.export.presets().then(setPresets, () => setPresets([]));
    void useExportJob.getState().resume();
  }, []);
  useEffect(() => {
    if (job.phase !== "running") setCancelling(false);
  }, [job.phase]);

  const set = (patch: Partial<ExportOptions>) => setO((cur) => ({ ...cur, ...patch }));
  const setMeta = (patch: Partial<MetaFields>) => setO((cur) => ({ ...cur, meta: { ...cur.meta, ...patch } }));
  const fmt = formatById(formats, o.format);
  const loop = project?.loop_region ?? null;
  // Positions as the ruler writes them: "5", or "5:3" inside a bar.
  const runs = meterRuns(project?.time_signature ?? [4, 4], project?.meter_changes);
  const at = (beat: number) => formatPositionIn(runs, beat).replace(/:000$/, "").replace(/:1$/, "");
  const rows = useMemo(() => stemRows(project?.tracks ?? []), [project?.tracks]);
  const chosen = new Set(o.tracks ?? defaultStems(project?.tracks ?? []));
  const blocked = problem(o, project, formats);
  const busy = job.phase === "starting" || job.phase === "running";
  const close = () => setDialog(null);

  const go = () => {
    if (blocked || busy) return;
    saveOptions(o, songOf(project));
    void job.start(buildRequest(o, formats));
  };
  const cancel = () => {
    setCancelling(true);
    void job.cancel();
  };
  const toggleTrack = (id: number, on: boolean) => {
    const next = new Set(chosen);
    if (on) next.add(id);
    else next.delete(id);
    set({ tracks: rows.map((r) => r.track.id).filter((t) => next.has(t)) });
  };

  const radio = <T extends string>(name: string, value: T, cur: T, onPick: (v: T) => void, label: ReactNode, disabled = false, title?: string) => (
    <label className={`ex-radio${disabled ? " disabled" : ""}`} title={title}>
      <input type="radio" name={name} checked={cur === value} disabled={disabled} onChange={() => onPick(value)} />
      {label}
    </label>
  );
  const numIn = (value: number, onValue: (v: number) => void, attrs: { min?: number; max?: number; step?: number; label?: string; width?: number } = {}) => (
    <input
      type="number"
      aria-label={attrs.label}
      style={attrs.width ? { width: attrs.width } : undefined}
      min={attrs.min}
      max={attrs.max}
      step={attrs.step ?? 0.1}
      value={Number.isFinite(value) ? value : ""}
      onChange={(e) => onValue(e.target.value === "" ? NaN : Number(e.target.value.replace(",", ".")))}
    />
  );
  const text = (k: keyof MetaFields, label: string, placeholder = "") => (
    <label className="exd-meta-field">
      <span>{label}</span>
      <input value={o.meta[k]} placeholder={placeholder} onChange={(e) => setMeta({ [k]: e.target.value })} />
    </label>
  );

  const showForm = job.phase === "idle" || job.phase === "failed" || job.phase === "cancelled";

  return (
    <div className="overlay" onPointerDown={() => close()}>
      <div
        className="fd ex exd"
        role="dialog"
        aria-label="Export"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          holdKeys(e);
          if (e.key === "Escape") close();
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && showForm) go();
        }}
      >
        <div className="help-head">
          Export
          <DialogClose onClose={close} title="Close (an export keeps running)" />
        </div>

        {showForm && (
          <div className="fd-body ex-grid">
            {presets.length > 0 && (
              <>
                <span className="ex-label">Preset</span>
                <div className="ex-row">
                  <select
                    aria-label="Start from a preset"
                    value=""
                    onChange={(e) => {
                      const p = presets.find((x) => x.id === e.target.value);
                      if (p) setO((cur) => fitToFormats(applyPreset(cur, p), formats));
                    }}
                  >
                    <option value="">Start from a preset…</option>
                    {presets.map((p) => (
                      <option key={p.id} value={p.id} title={p.description}>
                        {p.name}
                      </option>
                    ))}
                  </select>
                </div>
              </>
            )}

            <span className="ex-label">Render</span>
            <div className="ex-row">
              {radio("what", "mix", o.what, (what) => set({ what }), "Mix", false, "The whole song in one file")}
              {radio("what", "stems", o.what, (what) => set({ what }), "Stems", false, "One file per track, for mixing elsewhere")}
              {radio("what", "both", o.what, (what) => set({ what }), "Mix + stems")}
              {radio("what", "sections", o.what, (what) => set({ what }), project?.markers.length ? "Sections" : "Sections (no markers)", !project?.markers.length, project?.markers.length ? "One file per section between the markers" : "Add markers on the ruler first: each section becomes a file")}
            </div>

            {(o.what === "stems" || o.what === "both") && (
              <>
                <span className="ex-label">Stems</span>
                <div className="exd-stems">
                  <div className="exd-tracklist">
                    {rows.length === 0 && <div className="fd-dir">The project has no tracks.</div>}
                    {rows.map(({ track, depth }) => (
                      <label key={track.id} className="exd-track" style={{ paddingLeft: 4 + depth * 14 }}>
                        <input type="checkbox" checked={chosen.has(track.id)} onChange={(e) => toggleTrack(track.id, e.target.checked)} />
                        <span className="exd-swatch" style={{ background: track.color || undefined }} />
                        <span className="exd-tname">{track.name}</span>
                        {track.kind !== "instrument" && <span className="exd-kind">{track.kind}</span>}
                        {track.mute && <span className="exd-kind">muted</span>}
                      </label>
                    ))}
                  </div>
                  <div className="exd-stem-opts">
                    <button className="exd-small" onClick={() => set({ tracks: rows.map((r) => r.track.id) })}>
                      All
                    </button>
                    <button className="exd-small" onClick={() => set({ tracks: [] })}>
                      None
                    </button>
                    <button className="exd-small" onClick={() => set({ tracks: null })} title="Top-level unmuted tracks and the returns">
                      Default
                    </button>
                    <label className="ex-inline" title="Each stem has the master's effects on it. Off, for someone who will mix the song again.">
                      <input type="checkbox" checked={o.masterFx} onChange={(e) => set({ masterFx: e.target.checked })} />
                      through the master chain
                    </label>
                    <label className="ex-inline" title="Every stem is turned up or down by the same amount as the mix, so that together they sound like it">
                      <input type="checkbox" checked={o.sameGainAsMix} onChange={(e) => set({ sameGainAsMix: e.target.checked })} />
                      same gain as the mix (stems sum back to it)
                    </label>
                  </div>
                </div>
              </>
            )}

            <span className="ex-label">Range</span>
            <div className="ex-row">
              {o.what === "sections" ? (
                // One file per marker, whatever range was chosen for a mix.
                <span>{`${project?.markers.length ?? 0} ${project?.markers.length === 1 ? "section" : "sections"}, each up to the next marker`}</span>
              ) : (
                <>
                  {radio("range", "song", o.range, (range) => set({ range }), "Song")}
                  {radio("range", "loop", o.range, (range) => set({ range }), loop ? `Loop (bar ${at(loop[0])} to ${at(loop[1])})` : "Loop (none set)", !loop, loop ? undefined : "Drag along the top of the playlist's ruler to set a loop first")}
                  {radio("range", "selection", o.range, (range) => set({ range }), "Bars")}
                </>
              )}
              {o.range === "selection" && o.what !== "sections" && (
                <span className="ex-inline">
                  <BarInput beat={o.fromBeats} show={at} read={(s) => parsePositionIn(runs, s)} onBeat={(fromBeats) => set({ fromBeats })} label="From bar" />
                  to
                  <BarInput beat={o.toBeats} show={at} read={(s) => parsePositionIn(runs, s)} onBeat={(toBeats) => set({ toBeats })} label="To bar" />
                </span>
              )}
              <label className="ex-inline" title="Seconds kept after the end, so reverbs and echoes can ring out">
                tail {numIn(o.tailSeconds, (tailSeconds) => set({ tailSeconds }), { min: 0, max: 60, step: 0.5, label: "Tail seconds" })}s
              </label>
              <label className="ex-inline" title="Fold the tail back onto the start, so an exported loop repeats without a gap">
                <input type="checkbox" checked={o.wrapTail} onChange={(e) => set({ wrapTail: e.target.checked })} />
                wrap tail
              </label>
            </div>

            <span className="ex-label">Format</span>
            <div className="ex-row">
              <select aria-label="Format" value={o.format} disabled={!formats.length} onChange={(e) => setO((cur) => fitToFormats({ ...cur, format: e.target.value }, formats))}>
                {!formats.length && <option value={o.format}>{formatsError ? "unavailable" : "loading…"}</option>}
                {formats.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.name} (.{f.ext})
                  </option>
                ))}
              </select>
              {fmt && !fmt.lossy && fmt.bit_depths.length > 0 && (
                <select aria-label="Bit depth" value={o.bitDepth} onChange={(e) => set({ bitDepth: e.target.value as ExportBitDepth })}>
                  {fmt.bit_depths.map((d) => (
                    <option key={d} value={d}>
                      {DEPTH_LABEL[d] ?? d}
                    </option>
                  ))}
                </select>
              )}
              {fmt?.lossy && fmt.bitrates_kbps.length > 0 && (
                <select aria-label="Bitrate" value={o.bitrateKbps} onChange={(e) => set({ bitrateKbps: Number(e.target.value) })}>
                  {fmt.bitrates_kbps.map((b) => (
                    <option key={b} value={b}>
                      {b} kbps
                    </option>
                  ))}
                </select>
              )}
              <select aria-label="Sample rate" value={o.sampleRate} onChange={(e) => set({ sampleRate: Number(e.target.value) })}>
                {SAMPLE_RATES.map((r) => (
                  <option key={r} value={r}>
                    {r / 1000} kHz
                  </option>
                ))}
              </select>
              {showsDither(fmt, o.bitDepth) && (
                <label className="ex-inline" title="A trace of noise that hides the rounding when the file has fewer bits than the mix. Leave it on, except for a file that will be worked on further.">
                  dither
                  <select aria-label="Dither" value={o.dither} onChange={(e) => set({ dither: e.target.value as ExportOptions["dither"] })}>
                    <option value="none">none</option>
                    <option value="tpdf">TPDF</option>
                    <option value="shaped">noise-shaped</option>
                  </select>
                </label>
              )}
              <span className="exd-seg">
                {radio("channels", "stereo", o.channels, (channels) => set({ channels }), "Stereo")}
                {radio("channels", "mono", o.channels, (channels) => set({ channels }), "Mono")}
              </span>
            </div>

            <span className="ex-label">Normalise</span>
            <div className="ex-row">
              {radio("norm", "none", o.normalize, (normalize) => set({ normalize }), "Off", false, "The level stays as mixed")}
              {radio("norm", "peak", o.normalize, (normalize) => set({ normalize }), "Peak", false, "Turns the whole file up or down until its highest peak is at the level you give")}
              {radio("norm", "lufs", o.normalize, (normalize) => set({ normalize }), "Loudness", false, "Turns the whole file up or down to a loudness, as streaming services measure it")}
              {o.normalize === "peak" && (
                <label className="ex-inline">
                  to {numIn(o.peakDb, (peakDb) => set({ peakDb }), { max: 0, label: "Peak dB" })} dB
                </label>
              )}
              {o.normalize === "lufs" && (
                <>
                  <label className="ex-inline" title="Loudness in LUFS: closer to 0 is louder. Streaming services play at about -14.">
                    to {numIn(o.lufs, (lufs) => set({ lufs }), { min: -40, max: 0, step: 0.5, label: "Target LUFS" })} LUFS
                  </label>
                  <label className="ex-inline" title="No peak goes above this, also after the file is turned into MP3 and the like">
                    ceiling {numIn(o.truePeakDb, (truePeakDb) => set({ truePeakDb }), { min: -10, max: 0, label: "True peak ceiling" })} dBTP
                  </label>
                  <label className="ex-inline" title="Holds back the peaks that would go over the ceiling. Off, the file stays quieter instead.">
                    <input type="checkbox" checked={o.limit} onChange={(e) => set({ limit: e.target.checked })} />
                    limiter
                  </label>
                </>
              )}
            </div>
            {o.normalize === "lufs" && (
              <>
                <span />
                <div className="ex-row exd-presets">
                  {LUFS_PRESETS.map((p) => (
                    <button
                      key={p.name}
                      className={`exd-small${o.lufs === p.lufs && o.truePeakDb === p.true_peak_db ? " on" : ""}`}
                      onClick={() => set({ lufs: p.lufs, truePeakDb: p.true_peak_db })}
                    >
                      {p.name} {p.lufs}
                    </button>
                  ))}
                </div>
              </>
            )}

            <span className="ex-label">Tags</span>
            <div className="exd-meta">
              {text("title", "Title")}
              {text("artist", "Artist")}
              {text("album", "Album")}
              <label className={`exd-meta-field${isrcOk(o.meta.isrc) ? "" : " bad"}`} title="The recording's own code, given by a distributor or label. Leave it empty if you have none.">
                <span>ISRC</span>
                <input value={o.meta.isrc} placeholder="CC-XXX-YY-NNNNN" onChange={(e) => setMeta({ isrc: e.target.value })} />
              </label>
              <label className="exd-meta-field exd-wide">
                <span>Cover</span>
                <input value={o.meta.cover} placeholder="path to a PNG or JPEG on the studio's machine" onChange={(e) => setMeta({ cover: e.target.value })} />
              </label>
              {moreTags && (
                <>
                  {text("album_artist", "Album artist")}
                  {text("date", "Date", "2026")}
                  {text("genre", "Genre")}
                  {text("track_number", "Track #")}
                  {text("composer", "Composer")}
                  {text("copyright", "Copyright")}
                  <label className="exd-meta-field exd-wide">
                    <span>Comment</span>
                    <input value={o.meta.comment} onChange={(e) => setMeta({ comment: e.target.value })} />
                  </label>
                </>
              )}
              <button className="exd-small exd-more" onClick={() => setMoreTags(!moreTags)}>
                {moreTags ? "Fewer tags" : "More tags…"}
              </button>
            </div>

            <span className="ex-label">{o.what === "mix" ? "File" : "Folder"}</span>
            <div className="ex-row">
              <input
                className="ex-path"
                aria-label="Output path"
                value={o.path}
                onChange={(e) => set({ path: e.target.value })}
                placeholder={o.what === "mix" ? "file or folder (empty: the studio's exports folder)" : "folder (empty: the studio's exports folder)"}
              />
              <button aria-expanded={folder !== null} onClick={() => setFolder(folder === null ? folderOf(o.path) : null)}>
                Choose folder…
              </button>
            </div>
            {folder !== null && (
              <>
                <span />
                <div className="ex-folder">
                  <FolderBrowser dir={folder} onDir={setFolder} selected="" onPick={() => {}} onOpen={() => {}} canMakeFolder />
                  <button
                    className="on"
                    disabled={!folder}
                    onClick={() => {
                      set({ path: intoFolder(o.path, folder, o.what) });
                      setFolder(null);
                    }}
                  >
                    Use this folder
                  </button>
                </div>
              </>
            )}

            {(job.error || formatsError || (blocked && formats.length > 0)) && (
              <>
                <span />
                <div className="fd-error" role="alert">
                  {job.error ?? (formatsError ? `Could not list the formats: ${formatsError}` : blocked)}
                </div>
              </>
            )}
            {job.phase === "cancelled" && (
              <>
                <span />
                <div className="fd-dir">Export cancelled.</div>
              </>
            )}
          </div>
        )}

        {busy && (
          <div className="fd-body">
            <ProgressView progress={job.progress} />
            {job.error && <div className="fd-error">{job.error}</div>}
          </div>
        )}

        {job.phase === "done" && (
          <div className="fd-body">
            <ResultView files={job.files} target={o.normalize === "lufs" ? o.lufs : null} />
          </div>
        )}

        <div className="fd-foot">
          {job.phase === "done" && <button onClick={() => job.reset()}>Change options</button>}
          {busy && (
            <button onClick={cancel} disabled={cancelling || job.phase === "starting"}>
              {cancelling ? "Cancelling…" : "Cancel export"}
            </button>
          )}
          <button onClick={close} title={busy ? "Close this; the export goes on" : undefined}>
            {busy ? "Hide" : "Close"}
          </button>
          {showForm && (
            <button className="on" disabled={!!blocked || !formats.length} onClick={go} title="Ctrl+Enter">
              Export
            </button>
          )}
          {job.phase === "done" && (
            <button
              className="on"
              onClick={() => {
                job.reset();
                go();
              }}
            >
              Export again
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

/** A place in the song typed as the ruler shows it: a bar, or a bar and beat ("5", "5:3"). */
function BarInput({ beat, show, read, onBeat, label }: { beat: number; show: (beat: number) => string; read: (text: string) => number | null; onBeat: (beat: number) => void; label: string }) {
  const [text, setText] = useState<string | null>(null);
  return (
    <input
      className="exd-place"
      aria-label={label}
      title={`${label}, as on the ruler: 5, or 5:3 for its third beat`}
      value={text ?? show(beat)}
      onFocus={(e) => e.target.select()}
      onChange={(e) => {
        setText(e.target.value);
        const b = read(e.target.value);
        if (b !== null) onBeat(b);
      }}
      onBlur={() => setText(null)}
    />
  );
}
