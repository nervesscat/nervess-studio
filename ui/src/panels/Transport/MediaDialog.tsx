import { useEffect, useRef, useState } from "react";
import { api } from "../../api/client";
import type { MediaPool, MediaSearch } from "../../api/types";
import { useStudio } from "../../store";
import { parseFolders, size, sortPool } from "./media";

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
    api.media.list().then(setPool, (e) => setError(String(e)));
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
          <button className="icon-btn" onClick={close}>
            ×
          </button>
        </div>
        <div className="fd-body">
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
