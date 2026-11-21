import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { soundbanksApi } from "../../api/soundbanks";
import type { Soundbank, SoundbankFormat, SoundbankStatus } from "../../api/types";
import { Segmented } from "../../components/Segmented";
import { Select } from "../../components/Select";
import { useStudio } from "../../store";
import { familiesOf, filterBanks, fmtBytes, licenceTone, percent, progressText, STATE_LABEL, type Scope } from "./model";
import "./soundbanks.css";

const SCOPES: Scope[] = ["all", "mine", "available"];
const SCOPE_LABELS = ["All", "Mine", "Catalog"];
const FORMATS: SoundbankFormat[] = ["sf2", "sfz", "wav_folder"];

/**
 * The soundbank library: every bank the studio knows (downloaded, linked from the user's disk, or
 * offered by the vetted catalog) with its licence and attribution; download on request, link a
 * folder or a URL, and play one on the selected track. A project that links a bank this machine
 * lacks says so at the top, with "Fetch again".
 */
export function Soundbanks() {
  const project = useStudio((s) => s.project);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const [banks, setBanks] = useState<Soundbank[]>([]);
  const [status, setStatus] = useState<SoundbankStatus | null>(null);
  const [text, setText] = useState("");
  const [family, setFamily] = useState("");
  const [scope, setScope] = useState<Scope>("all");
  const [selected, setSelected] = useState<string | null>(null);
  const [programs, setPrograms] = useState<string[]>([]);
  const [preset, setPreset] = useState("");
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);

  const links = project?.soundbanks;
  const refresh = useCallback(() => {
    soundbanksApi
      .list()
      .then((l) => {
        setBanks(l.soundbanks);
        setLoaded(true);
      })
      .catch((e: Error) => setError(e.message));
    soundbanksApi
      .status()
      .then(setStatus)
      .catch(() => undefined);
  }, []);
  // Load on open, and again when the project's links change (assign, undo, open another project).
  useEffect(refresh, [refresh, links]);

  // While a download runs, follow it; when one ends, the list changes.
  const running = status?.downloads.some((d) => d.progress.state === "running") ?? false;
  useEffect(() => {
    if (!running) return;
    const t = setInterval(refresh, 1000);
    return () => clearInterval(t);
  }, [running, refresh]);
  const doneCount = status?.downloads.filter((d) => d.progress.state === "done").length ?? 0;
  useEffect(() => {
    if (doneCount) refresh();
  }, [doneCount, refresh]);

  // A download that failed says why, once (the transfer runs in the background, so the call that
  // started it had already answered).
  const reported = useRef(new Set<string>());
  useEffect(() => {
    for (const d of status?.downloads ?? []) {
      // A new attempt may fail the same way again: it is reported again.
      if (d.progress.state === "running") for (const k of [...reported.current]) if (k.startsWith(`${d.id}:`)) reported.current.delete(k);
      if (d.progress.state !== "failed") continue;
      const key = `${d.id}:${d.progress.error}`;
      if (reported.current.has(key)) continue;
      reported.current.add(key);
      setError(`Download of ${d.id} failed: ${d.progress.error}`);
    }
  }, [status]);

  const progress = useCallback((id: string) => status?.downloads.find((d) => d.id === id)?.progress, [status]);
  const shown = useMemo(() => filterBanks(banks, text, family, scope), [banks, text, family, scope]);
  const families = useMemo(() => familiesOf(banks), [banks]);
  const current = banks.find((b) => b.id === selected) ?? null;
  const here = current && (current.state === "downloaded" || current.state === "linked");

  // The presets of the selected SoundFont.
  useEffect(() => {
    setPreset("");
    setPrograms([]);
    if (current && here && current.format === "sf2") {
      let live = true;
      soundbanksApi
        .programs(current.id)
        .then((p) => live && setPrograms(p.programs))
        .catch(() => undefined);
      return () => {
        live = false;
      };
    }
  }, [current?.id, here, current?.format]); // eslint-disable-line react-hooks/exhaustive-deps

  const run = (what: Promise<unknown>) =>
    what
      .then(() => setError(null))
      .catch((e: Error) => setError(e.message))
      .finally(refresh);

  const track = project?.tracks.find((t) => t.id === selectedTrack);
  const canUse = !!track && track.kind === "instrument";
  const problems = status?.links.filter((l) => l.state !== "ok") ?? [];

  return (
    <div className="sbk" data-testid="soundbanks">
      {problems.length > 0 && (
        <div className="sbk-banner" role="alert">
          {problems.map((l) => (
            <div key={l.id} className="sbk-problem">
              <span>
                <b>{l.name}</b>: {l.message}
              </span>
              {l.can_fetch && progress(l.id)?.state !== "running" && (
                <button onClick={() => run(soundbanksApi.download(l.id))}>Fetch again</button>
              )}
              {progress(l.id)?.state === "running" && <span className="sbk-dim">{progressText(progress(l.id))}</span>}
            </div>
          ))}
        </div>
      )}
      <div className="sbk-bar">
        <input
          type="search"
          placeholder="Search soundbanks, licences"
          aria-label="Search soundbanks"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => e.stopPropagation()}
        />
        <Segmented value={SCOPES.indexOf(scope)} options={SCOPE_LABELS} onChange={(i) => setScope(SCOPES[i])} label="Show" showLabel={false} />
        <Select
          value={family}
          title="Instrument family"
          width={92}
          options={[{ value: "", label: "Any family" }, ...families.map((f) => ({ value: f, label: f }))]}
          onChange={setFamily}
        />
        <button className={adding ? "on" : ""} onClick={() => setAdding(!adding)} title="Link a bank from disk or add one by URL">
          + Add
        </button>
      </div>
      {adding && (
        <AddForm
          onDone={(id) => {
            setAdding(false);
            setSelected(id);
            refresh();
          }}
          onError={setError}
        />
      )}
      {error && (
        <div className="sbk-error" role="alert" onClick={() => setError(null)}>
          {error}
        </div>
      )}
      <div className="sbk-head">
        <span>Name</span>
        <span>Format</span>
        <span className="sbk-r">Size</span>
        <span>Licence</span>
        <span />
      </div>
      <div className="sbk-list" role="listbox" aria-label="Soundbanks">
        {shown.map((b) => {
          const p = progress(b.id);
          const pc = percent(p);
          const busy = p?.state === "running";
          return (
            <div
              key={b.id}
              role="option"
              aria-selected={b.id === selected}
              className={`sbk-row${b.id === selected ? " on" : ""} st-${b.state}`}
              onClick={() => setSelected(b.id)}
              title={b.notes || b.name}
            >
              <span className="sbk-name">
                {b.name}
                <small>{b.family}</small>
              </span>
              <span className="sbk-fmt">{b.format === "wav_folder" ? "WAV" : b.format.toUpperCase()}</span>
              <span className="sbk-r sbk-dim">{fmtBytes(b.size_bytes)}</span>
              <span className={`sbk-lic ${licenceTone(b)}`} title={b.attribution || b.licence.name || b.licence.id}>
                {b.licence.id}
              </span>
              <span className="sbk-act">
                {busy ? (
                  <span className="sbk-prog" title={progressText(p)}>
                    <i style={{ width: `${pc ?? 100}%` }} className={pc === null ? "indeterminate" : ""} />
                  </span>
                ) : b.state === "available" || (b.state === "missing" && b.downloadable) ? (
                  <button
                    disabled={!b.downloadable}
                    onClick={(e) => {
                      e.stopPropagation();
                      run(soundbanksApi.download(b.id));
                    }}
                    title={b.downloadable ? `Download ${fmtBytes(b.size_bytes)}` : "Its licence does not allow downloading"}
                  >
                    Get
                  </button>
                ) : (
                  <span className={`sbk-state ${b.state}`}>{STATE_LABEL[b.state]}</span>
                )}
              </span>
            </div>
          );
        })}
        {loaded && shown.length === 0 && <div className="sbk-empty">No soundbanks match. Add one from disk, or clear the search.</div>}
        {!loaded && !error && <div className="sbk-empty">Loading the library…</div>}
      </div>
      {current && (
        <div className="sbk-detail" data-testid="soundbank-detail">
          <div className="sbk-title">
            {current.name} <small>{current.family} · {current.format.toUpperCase()}</small>
          </div>
          <div className="sbk-kv">
            <span>Licence</span>
            <span>
              {current.licence.url ? (
                <a href={current.licence.url} target="_blank" rel="noreferrer noopener">
                  {current.licence.name || current.licence.id}
                </a>
              ) : (
                current.licence.name || current.licence.id
              )}
              {!current.licence.redistributable && <em> (link only: never offered for download)</em>}
            </span>
            <span>Credit</span>
            <span>{current.attribution || (licenceTone(current) === "free" ? "none required" : "—")}</span>
            {current.source_url && (
              <>
                <span>Source</span>
                <span className="sbk-url">{current.source_url}</span>
              </>
            )}
            {current.linked_path && (
              <>
                <span>On disk</span>
                <span className="sbk-url">{current.linked_path}</span>
              </>
            )}
            {current.notes && (
              <>
                <span>About</span>
                <span>{current.notes}</span>
              </>
            )}
          </div>
          <div className="sbk-actions">
            {programs.length > 1 && (
              <Select
                value={preset}
                title="SoundFont preset"
                width={130}
                options={[{ value: "", label: programs[0] + " (first)" }, ...programs.slice(1).map((p) => ({ value: p, label: p }))]}
                onChange={setPreset}
              />
            )}
            <button
              className="primary"
              disabled={!here || !canUse}
              title={!here ? "Download or link it first" : canUse ? `Play it on ${track?.name}` : "Select an instrument track first"}
              onClick={() => track && run(soundbanksApi.assign(track.id, current.id, preset))}
            >
              Use on {canUse ? track?.name : "track"}
            </button>
            {current.state !== "available" && (
              <button
                title={current.linked_path ? "Forget it (the files on your disk stay)" : "Delete the downloaded files"}
                onClick={() => {
                  run(soundbanksApi.remove(current.id));
                  setSelected(null);
                }}
              >
                Remove
              </button>
            )}
          </div>
        </div>
      )}
      <div className="sbk-status">
        {banks.filter((b) => b.state === "downloaded" || b.state === "linked").length} in your library · {banks.filter((b) => b.state === "available").length} in the catalog
      </div>
    </div>
  );
}

/** Link a bank on disk, or add one by URL (downloaded only when asked). */
function AddForm({ onDone, onError }: { onDone: (id: string) => void; onError: (e: string) => void }) {
  const [source, setSource] = useState("");
  const [name, setName] = useState("");
  const [licence, setLicence] = useState("");
  const [credit, setCredit] = useState("");
  const [format, setFormat] = useState<SoundbankFormat>("sf2");
  const isUrl = /^https?:\/\//i.test(source.trim());
  const submit = () =>
    soundbanksApi
      .add({
        ...(isUrl ? { url: source.trim(), format } : { path: source.trim() }),
        ...(name.trim() ? { name: name.trim() } : {}),
        ...(licence.trim() ? { licence_id: licence.trim() } : {}),
        ...(credit.trim() ? { attribution: credit.trim() } : {}),
      })
      .then((r) => onDone(r.soundbank.id))
      .catch((e: Error) => onError(e.message));
  return (
    <form
      className="sbk-add"
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <input placeholder="Path of an .sf2 / .sfz / folder, or an https URL" aria-label="Path or URL" value={source} onChange={(e) => setSource(e.target.value)} onKeyDown={(e) => e.stopPropagation()} />
      <input placeholder={isUrl ? "Name (required)" : "Name"} aria-label="Name" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.stopPropagation()} />
      <input placeholder="Licence (CC0-1.0, CC-BY-4.0…)" aria-label="Licence" value={licence} onChange={(e) => setLicence(e.target.value)} onKeyDown={(e) => e.stopPropagation()} />
      <input placeholder="Credit text, if the licence asks" aria-label="Credit" value={credit} onChange={(e) => setCredit(e.target.value)} onKeyDown={(e) => e.stopPropagation()} />
      {isUrl && (
        <Select value={format} title="Format" width={84} options={FORMATS.map((f) => ({ value: f, label: f }))} onChange={setFormat} />
      )}
      <button type="submit" className="primary" disabled={!source.trim() || (isUrl && !name.trim())}>
        {isUrl ? "Add URL" : "Link"}
      </button>
    </form>
  );
}
