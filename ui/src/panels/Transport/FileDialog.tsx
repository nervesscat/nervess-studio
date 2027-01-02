import { useCallback, useEffect, useState } from "react";
import { api } from "../../api/client";
import type { FileEntry } from "../../api/types";
import { useStudio } from "../../store";
import { DemoList } from "./DemoList";
import { FolderBrowser } from "./FolderBrowser";
import { inFolder, replaces } from "./saveTarget";
import { DialogClose } from "../../components";
import { askConfirm } from "../../overlays/questions";
import { leaveSong } from "./actions";
import { when } from "../../lib/when";
import { Loading } from "../../components/Loading";
import { useNameSelected } from "../../lib/useNameSelected";


/** Modal "Open project" (recent, autosaves, a path) and "Save as" (a name or path). */
export function FileDialog() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const projectName = useStudio((s) => s.project?.name ?? "Untitled");
  const [recent, setRecent] = useState<FileEntry[]>([]);
  const [autosaves, setAutosaves] = useState<FileEntry[]>([]);
  const [dir, setDir] = useState("");
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** How the lists came: null while they are on their way, "ok", or what went wrong. */
  const [listed, setListed] = useState<string | null>(null);
  /** The folder the browser shows; relative names in Save as go there. */
  const [folder, setFolder] = useState("");
  const field = useNameSelected(dialog === "saveAs", path, projectName);
  const onFolder = useCallback((d: string) => setFolder(d), []);

  useEffect(() => {
    if (dialog !== "open" && dialog !== "saveAs") return;
    setError(null);
    setPath(dialog === "saveAs" ? projectName : "");
    api.files.current().then((c) => setDir(c.projects_dir ?? ""), () => {});
    // Save as reads the recents too: to ask before replacing another project's file.
    setListed(null);
    const recents = api.files.recent().then(setRecent, (e) => {
      setRecent([]);
      throw e;
    });
    const saved = dialog === "open" ? api.files.autosaves().then(setAutosaves, () => setAutosaves([])) : null;
    Promise.all([recents, saved]).then(
      () => setListed("ok"),
      () => setListed("Could not read the recent projects."),
    );
  }, [dialog, projectName]);

  if (dialog !== "open" && dialog !== "saveAs") return null;
  const close = () => setDialog(null);

  const go = async (typed: string) => {
    if (!typed.trim()) return;
    const target = dialog === "saveAs" ? inFolder(folder, typed) : typed;
    if (dialog === "open" && !(await leaveSong())) return;
    setBusy(true);
    setError(null);
    try {
      if (dialog === "open") {
        await api.files.open(target);
        useStudio.getState().note("project_open", { path: target });
      } else {
        const other = replaces(recent, dir, target, useStudio.getState().project?.file?.path ?? null);
        if (other && !(await askConfirm(`Replace “${other.name}”?`, "Replace", { hint: `It is already saved at ${other.path}.`, danger: true }))) return;
        await api.files.saveAs(target);
      }
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const list = (title: string, entries: FileEntry[]) =>
    entries.length > 0 && (
      <section>
        <h4>{title}</h4>
        <div className="fd-list">
          {entries.map((f) => (
            <button
              key={f.path}
              className={`fd-item${path === f.path ? " is-selected" : ""}`}
              onClick={() => setPath(f.path)}
              onDoubleClick={() => void go(f.path)}
              title={f.path}
            >
              <span className="fd-name">{f.name}</span>
              <span className="fd-path">{f.path}</span>
              <span className="fd-when">{when(f.at * 1000)}</span>
            </button>
          ))}
        </div>
      </section>
    );

  return (
    <div className="overlay" onPointerDown={close}>
      <div
        className="fd"
        role="dialog"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <div className="help-head">
          {dialog === "open" ? "Open project" : "Save project as"}
          <DialogClose onClose={close} />
        </div>
        <div className="fd-body">
          {dialog === "open" && list("Recent", recent)}
          {dialog === "open" && list("Autosaves", autosaves)}
          {dialog === "open" && listed === null && <Loading />}
          {dialog === "open" && listed !== null && listed !== "ok" && <div className="fd-error">{listed}</div>}
          {dialog === "open" && listed === "ok" && recent.length === 0 && autosaves.length === 0 && (
            <div className="muted">No recent projects yet. Open a demo song, or type a path below.</div>
          )}
          {dialog === "open" && <DemoList onOpened={close} />}
          <section>
            <h4>{dialog === "open" ? "Browse" : "Save in"}</h4>
            <FolderBrowser
              dir={folder}
              onDir={onFolder}
              selected={path}
              onPick={(p) => setPath(dialog === "saveAs" ? (p.split(/[\\/]/).pop() ?? p) : p)}
              onOpen={(p) => void go(p)}
              canMakeFolder={dialog === "saveAs"}
            />
          </section>
          <label className="fd-path-row">
            <span>{dialog === "open" ? "Path" : "Name or path"}</span>
            <input
              ref={field}
              autoFocus
              value={path}
              placeholder={dialog === "open" ? "song.nervess or /full/path.nervess" : "My song"}
              onChange={(e) => setPath(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void go(path);
              }}
            />
          </label>
          {dialog === "saveAs" && folder && <div className="fd-dir">A name goes in {folder}; “.nervess” is added when missing.</div>}
          {dialog === "open" && dir && <div className="fd-dir">Relative paths open from {dir}.</div>}
          {error && <div className="fd-error">{error}</div>}
        </div>
        <div className="fd-foot">
          <button onClick={close}>Cancel</button>
          <button className="on" disabled={busy || !path.trim()} onClick={() => void go(path)}>
            {dialog === "open" ? "Open" : "Save"}
          </button>
        </div>
      </div>
    </div>
  );
}
