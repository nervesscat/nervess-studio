import { useEffect, useRef, useState } from "react";
import { api } from "../../api/client";
import type { ConsolidatePlan, MediaPool, MediaSearch, UnusedMedia } from "../../api/types";
import { useStudio } from "../../store";
import { parseFolders, size, sortPool } from "./media";
import { DialogClose } from "../../components";
import { errorText } from "../../overlays/toasts";
import { retryPeaks } from "../../lib/peaks";
import { Loading } from "../../components/Loading";

/** File > Audio files: every audio file the project plays, missing ones first. Opens by itself
 * when a project is opened with missing files. Search looks for them by name in folders; each
 * found file can be relinked (one undo step for all chosen links). */
export function MediaDialog() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const file = useStudio((s) => s.project?.file?.path ?? null);
  const [pool, setPool] = useState<MediaPool | null>(null);
  const [search, setSearch] = useState<MediaSearch | null>(null);
  const [folders, setFolders] = useState("");
  const [picked, setPicked] = useState<Record<string, string>>({});
  const [typed, setTyped] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const lastFile = useRef<string | null>(null);
  const [plan, setPlan] = useState<ConsolidatePlan | null>(null);
  const [unused, setUnused] = useState<UnusedMedia[] | null>(null);
  const [note, setNote] = useState<string | null>(null);

  // A project opened from a file with missing audio: say so at once.
  useEffect(() => {
    if (!file || file === lastFile.current) return;
    lastFile.current = file;
    api.media.list().then(
      (p) => {
        if (p.missing > 0 && useStudio.getState().dialog === null) setDialog("media");
      },
      () => {},
    );
  }, [file, setDialog]);

  useEffect(() => {
    if (dialog !== "media") return;
    setError(null);
    setSearch(null);
    setPicked({});
    setTyped({});
    setPlan(null);
    setUnused(null);
    setNote(null);
    setPool(null);
    retryPeaks();
    api.media.list().then(setPool, (e) => setError(errorText(e)));
  }, [dialog]);

  if (dialog !== "media") return null;
  const close = () => setDialog(null);
  const missing = pool?.files.filter((f) => !f.exists) ?? [];

  const run = async (f: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const doSearch = () =>
    run(async () => {
      const s = await api.media.search(parseFolders(folders));
      setSearch(s);
      if (!folders.trim()) setFolders(s.folders.join("\n"));
      const best: Record<string, string> = {};
      for (const f of s.found) if (f.candidates[0]) best[f.source] = f.candidates[0];
      setPicked(best);
    });
  const links = missing
    .map((m) => ({ from: m.source, to: (typed[m.source] ?? "").trim() || picked[m.source] || "" }))
    .filter((l) => l.to);
  const relink = () =>
    run(async () => {
      const p = await api.media.relink(links);
      setPool(p);
      setSearch(null);
      setPicked({});
      setTyped({});
      useStudio.getState().note("media_relink", { links: links.length });
    });

  const previewCollect = () => run(async () => setPlan(await api.media.consolidate(true)));
  const collect = () =>
    run(async () => {
      const done = await api.media.consolidate(false);
      setPlan(null);
      setNote(`Copied ${done.copies.length} file${done.copies.length === 1 ? "" : "s"} (${size(done.bytes)}) into the project's Audio folder.`);
      setPool(await api.media.list());
    });
  const findUnused = () => run(async () => setUnused(await api.media.unused()));
  const removeUnused = () =>
    run(async () => {
      if (!unused?.length) return;
      const { freed } = await api.media.removeUnused(unused.map((u) => u.path));
      setNote(`Deleted ${unused.length} unused file${unused.length === 1 ? "" : "s"}, ${size(freed)} freed.`);
      setUnused(null);
    });

  return (
    <div className="overlay" onPointerDown={close}>
      <div
        className="fd md"
        role="dialog"
        aria-label="Audio files"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <div className="help-head">
          {missing.length > 0 ? `${missing.length} audio file${missing.length === 1 ? "" : "s"} missing` : "Audio files"}
          <DialogClose onClose={close} />
        </div>
        <div className="fd-body">
          {!pool && !error && <Loading />}
          {pool && pool.files.length === 0 && <div className="muted">This project plays no audio files.</div>}
          {pool && pool.files.length > 0 && (
            <div className="fd-list md-list">
              {sortPool(pool.files).map((f) => {
                const found = search?.found.find((x) => x.source === f.source);
                return (
                  <div key={f.source} className={`md-item${f.exists ? "" : " is-missing"}`} title={f.path}>
                    <span className="fd-name">{f.source}</span>
                    <span className="fd-when">
                      {f.exists ? size(f.bytes) : "missing"} · {f.uses} use{f.uses === 1 ? "" : "s"}
                      {f.tracks.length ? ` · ${f.tracks.join(", ")}` : ""}
                    </span>
                    {!f.exists && (
                      <span className="md-fix">
                        {found && found.candidates.length > 0 ? (
                          <select value={picked[f.source] ?? ""} onChange={(e) => setPicked({ ...picked, [f.source]: e.target.value })}>
                            <option value="">Leave missing</option>
                            {found.candidates.map((c) => (
                              <option key={c} value={c}>
                                {c}
                              </option>
                            ))}
                          </select>
                        ) : (
                          found && <span className="muted">not found</span>
                        )}
                        <input
                          placeholder="or the file's full path"
                          value={typed[f.source] ?? ""}
                          onChange={(e) => setTyped({ ...typed, [f.source]: e.target.value })}
                        />
                      </span>
                    )}
                  </div>
                );
              })}
            </div>
          )}
          {missing.length > 0 && (
            <label className="md-folders">
              <span>Search in (one folder per line; empty: the project's folder, the studio's projects and samples, ~/Music)</span>
              <textarea rows={3} value={folders} onChange={(e) => setFolders(e.target.value)} />
            </label>
          )}
          {pool && <div className="fd-dir">Relative paths resolve in {pool.base}</div>}
          {file && pool && pool.files.length > 0 && (
            <section className="md-pool">
              <h4>Project folder</h4>
              <div className="md-actions">
                <button disabled={busy} onClick={() => void previewCollect()} title="Copy every file from elsewhere into the project's Audio folder">
                  Collect into project folder…
                </button>
                <button disabled={busy} onClick={() => void findUnused()} title="Files in Audio/ that nothing plays">
                  Find unused files…
                </button>
              </div>
              {plan && (
                <div className="md-plan">
                  {plan.copies.length === 0 ? (
                    <span className="muted">Every file is already in the project folder.</span>
                  ) : (
                    <>
                      <span>
                        Copies {plan.copies.length} file{plan.copies.length === 1 ? "" : "s"} ({size(plan.bytes)}) into Audio/ and relinks
                        the clips (one undo step).
                      </span>
                      <button className="on" disabled={busy} onClick={() => void collect()}>
                        Collect
                      </button>
                    </>
                  )}
                </div>
              )}
              {unused && (
                <div className="md-plan">
                  {unused.length === 0 ? (
                    <span className="muted">No unused files in Audio/.</span>
                  ) : (
                    <>
                      <span title={unused.map((u) => u.path).join("\n")}>
                        {unused.length} file{unused.length === 1 ? "" : "s"} ({size(unused.reduce((a, u) => a + u.bytes, 0))}) nothing plays,
                        not even a kept version. Deleting cannot be undone.
                      </span>
                      <button className="danger" disabled={busy} onClick={() => void removeUnused()}>
                        Delete
                      </button>
                    </>
                  )}
                </div>
              )}
            </section>
          )}
          {note && <div className="fd-dir">{note}</div>}
          {error && <div className="fd-error">{error}</div>}
        </div>
        <div className="fd-foot">
          {missing.length > 0 && (
            <button disabled={busy} onClick={() => void doSearch()}>
              {busy ? "Searching…" : "Search folders"}
            </button>
          )}
          <button onClick={close}>Close</button>
          {missing.length > 0 && (
            <button className="on" disabled={busy || links.length === 0} onClick={() => void relink()}>
              Relink {links.length || ""}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
