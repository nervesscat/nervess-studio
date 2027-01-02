import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useKept } from "../../lib/useKept";
import { soundbanksApi } from "../../api/soundbanks";
import type { DiscoverySource, Soundbank, SoundbankFormat, SoundbankStatus } from "../../api/types";
import { Segmented } from "../../components/Segmented";
import { Select } from "../../components/Select";
import { OFFLINE } from "../../lib/errors";
import { useStudio } from "../../store";
import { askConfirm } from "../../overlays/questions";
import { CLASS_LABEL, discoveryText, familiesOf, filterBanks, fmtBytes, formatName, plainName, groupBySource, isFound, licenceTone, percent, progressText, safeHref, STATE_LABEL, type Scope } from "./model";
import "./soundbanks.css";
import { Loading } from "../../components/Loading";

const SCOPES: Scope[] = ["all", "mine", "available", "found"];
const SCOPE_LABELS = ["All", "Mine", "Catalog", "Found"];
const FORMATS: SoundbankFormat[] = ["sf2", "sfz", "wav_folder"];

/**
 * The soundbank library: every bank the studio knows (downloaded, linked from the user's disk, or
 * offered by the vetted catalog) with its licence and attribution; download on request, link a
 * folder or a URL, and play one on the selected track. "Find free banks" reads the known public
 * sources and lists what it finds as candidates under Found, grouped by source, with the licence
 * as the scraper judged it and the line it judged it from; only open ones with a direct link can
 * be downloaded, the rest are links to their source. A project that links a bank this machine
 * lacks says so at the top, with "Fetch again".
 */
export function Soundbanks() {
  const project = useStudio((s) => s.project);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const [banks, setBanks] = useState<Soundbank[]>([]);
  const [status, setStatus] = useState<SoundbankStatus | null>(null);
  const [sources, setSources] = useState<DiscoverySource[]>([]);
  const [text, setText] = useKept("banks.text", "");
  const [family, setFamily] = useKept("banks.family", "");
  const [scope, setScope] = useKept<Scope>("banks.scope", "all");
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
        setError((e) => (e === OFFLINE ? null : e));
      })
      .catch((e: Error) => setError(e.message));
    soundbanksApi
      .status()
      .then(setStatus)
      .catch(() => undefined);
    soundbanksApi
      .sources()
      .then((r) => setSources(r.sources))
      .catch(() => undefined);
  }, []);
  // Load on open, and again when the project's links change (assign, undo, open another project).
  // And when the studio is back after it was away.
  const connected = useStudio((s) => s.connected);
  useEffect(() => {
    if (connected || !loaded) refresh();
  }, [refresh, links, connected]); // eslint-disable-line react-hooks/exhaustive-deps

  // While a download runs, follow it; when one ends, the list changes.
  const discovering = status?.discovery?.state === "running";
  const running = (status?.downloads.some((d) => d.progress.state === "running") ?? false) || discovering;
  useEffect(() => {
    if (!running) return;
    const t = setInterval(refresh, 1000);
    return () => clearInterval(t);
  }, [running, refresh]);
  const doneCount = (status?.downloads.filter((d) => d.progress.state === "done").length ?? 0) + (status?.discovery?.state === "done" ? 1 : 0);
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
    if (status?.discovery?.state === "failed" && !reported.current.has(`discovery:${status.discovery.error}`)) {
      reported.current.add(`discovery:${status.discovery.error}`);
      setError(`Discovery failed: ${status.discovery.error}`);
    }
  }, [status]);

  const progress = useCallback((id: string) => status?.downloads.find((d) => d.id === id)?.progress, [status]);
  const shown = useMemo(() => filterBanks(banks, text, family, scope), [banks, text, family, scope]);
  const families = useMemo(() => familiesOf(banks), [banks]);
  const groups = useMemo(() => (scope === "found" ? groupBySource(shown, sources) : []), [scope, shown, sources]);
  const sourceName = (id: string) => sources.find((s) => s.id === id)?.name ?? id;
  const lastReports = useMemo(() => (status?.discovery?.state === "done" ? status.discovery.reports : sources.flatMap((s) => (s.last_run ? [s.last_run] : []))), [status, sources]);
  const trouble = lastReports.flatMap((r) => r.errors.map((e) => `${r.name}: ${e}`));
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

  const row = (b: Soundbank) => {
    const p = progress(b.id);
    const pc = percent(p);
    const busy = p?.state === "running";
    const href = b.discovery && !b.downloadable ? safeHref(b.homepage) : null;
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
          {plainName(b.name)}
          <small>
            {b.family}
            {/* In a narrow pane the format and the size have no column: they stand here. */}
            <span className="sbk-more"> · {formatName(b.format)}{b.size_bytes ? ` · ${fmtBytes(b.size_bytes)}` : ""}</span>
          </small>
        </span>
        <span className="sbk-fmt">{formatName(b.format)}</span>
        <span className="sbk-r sbk-dim">{fmtBytes(b.size_bytes)}</span>
        <span className={`sbk-lic ${licenceTone(b)}`} title={b.discovery ? `${CLASS_LABEL[b.discovery.class]}: ${b.attribution || b.licence.name || b.licence.id}` : b.attribution || b.licence.name || b.licence.id}>
          {b.licence.id}
        </span>
        <span className="sbk-act">
          {busy ? (
            <span className="sbk-prog" title={progressText(p)}>
              <i style={{ width: `${pc ?? 100}%` }} className={pc === null ? "indeterminate" : ""} />
            </span>
          ) : href && b.state === "available" ? (
            <a className="sbk-src" href={href} target="_blank" rel="noreferrer noopener" onClick={(e) => e.stopPropagation()} title="Its licence or link does not allow the studio to download it: get it from the source">
              Source
            </a>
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
            <span className={`sbk-state ${b.state}`}>{b.bundled ? "With the app" : STATE_LABEL[b.state]}</span>
          )}
        </span>
      </div>
    );
  };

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
      <div className="sbk-find">
        <button
          disabled={discovering}
          onClick={() => run(soundbanksApi.discover())}
          title="Read the known public sources (FreePats, SFZ Instruments, Musical Artifacts) and list the free banks they offer as candidates. Nothing is downloaded."
        >
          Find free banks
        </button>
        <span className="sbk-dim" title={trouble.join("\n") || undefined}>
          {discoveryText(status?.discovery) ||
            (lastReports.length ? `Last run: ${lastReports.reduce((n, r) => n + r.found, 0)} found in ${lastReports.length} sources` : "")}
        </span>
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
        {scope === "found"
          ? groups.map((g) => (
              <div key={g.source} role="group" aria-label={g.name}>
                <div className="sbk-group">
                  <span>
                    {g.name} <small>{g.banks.length}</small>
                  </span>
                  {safeHref(g.site) && (
                    <a href={safeHref(g.site)!} target="_blank" rel="noreferrer noopener">
                      site
                    </a>
                  )}
                </div>
                {g.banks.map(row)}
              </div>
            ))
          : shown.map(row)}
        {loaded && shown.length === 0 && <div className="sbk-empty">No soundbanks match. Add one from disk, or clear the search.</div>}
        {!loaded && !error && <Loading className="sbk-empty" />}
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
            {current.discovery && (
              <>
                <span>Found by</span>
                <span>
                  {sourceName(current.discovery.source)}
                  {safeHref(current.homepage) && (
                    <>
                      {" · "}
                      <a href={safeHref(current.homepage)!} target="_blank" rel="noreferrer noopener">
                        its page
                      </a>
                    </>
                  )}
                </span>
                <span>Class</span>
                <span>
                  <b className={`sbk-class ${current.discovery.class}`}>{CLASS_LABEL[current.discovery.class]}</b>
                  {!current.downloadable && current.state === "available" && <em> · get it from the source: the studio does not download this one</em>}
                </span>
                <span>Evidence</span>
                <span data-testid="soundbank-evidence">
                  {current.discovery.evidence.line ? <q>{current.discovery.evidence.line}</q> : <i>nothing about a licence was found on the page</i>}
                  {safeHref(current.discovery.evidence.page) && (
                    <>
                      {" "}
                      <a href={safeHref(current.discovery.evidence.page)!} target="_blank" rel="noreferrer noopener">
                        read at
                      </a>
                    </>
                  )}
                </span>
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
            {(current.state !== "available" || isFound(current)) && !current.bundled && (
              <button
                title={
                  isFound(current)
                    ? "Drop this candidate; finding banks again does not bring it back"
                    : current.linked_path
                      ? "Forget it (the files on your disk stay)"
                      : "Delete the downloaded files"
                }
                onClick={async () => {
                  const downloaded = !isFound(current) && !current.linked_path;
                  if (downloaded && !(await askConfirm(`Remove “${current.name}”?`, "Remove", { hint: "Its downloaded files are deleted. You can download it again.", danger: true }))) return;
                  run(soundbanksApi.remove(current.id));
                  setSelected(null);
                }}
              >
                {isFound(current) ? "Dismiss" : "Remove"}
              </button>
            )}
          </div>
        </div>
      )}
      <div className="sbk-status">
        {loaded && (
          <>
            {banks.filter((b) => b.state === "downloaded" || b.state === "linked").length} in your library · {banks.filter((b) => b.state === "available" && !b.discovery).length} in the catalog · {banks.filter(isFound).length} found
          </>
        )}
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
