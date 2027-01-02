import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { ProjectVersion } from "../../api/types";
import { ProjectThumb } from "../../components/ProjectThumb";
import { useStudio } from "../../store";
import { describeSummary } from "./versions";
import { DialogClose } from "../../components";
import { when } from "../../lib/when";
import { errorText } from "../../overlays/toasts";
import { Loading } from "../../components/Loading";


/** File > Previous versions: the versions the open project's saves replaced, newest first, each
 * with a thumbnail and what it holds; Restore opens one as unsaved changes to the same file. */
export function VersionsDialog() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const file = useStudio((s) => s.project?.file?.path ?? null);
  const dirty = useStudio((s) => s.project?.file?.dirty ?? false);
  const [list, setList] = useState<ProjectVersion[] | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (dialog !== "versions") return;
    setError(null);
    setSelected(null);
    setList(null);
    api.files.versions().then(setList, (e) => setError(errorText(e)));
  }, [dialog]);

  if (dialog !== "versions") return null;
  const close = () => setDialog(null);
  const restore = async (path: string) => {
    setBusy(true);
    setError(null);
    try {
      await api.files.restoreVersion(path);
      useStudio.getState().note("version_restore", { backup: path });
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="overlay" onPointerDown={close}>
      <div
        className="fd"
        role="dialog"
        aria-label="Previous versions"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <div className="help-head">
          Previous versions
          <DialogClose onClose={close} />
        </div>
        <div className="fd-body">
          {!file && <div className="muted">The project has no file yet: save it, and each later save keeps the version it replaces.</div>}
          {file && !list && !error && <Loading />}
          {file && list && list.length === 0 && (
            <div className="muted">No previous versions yet: each save keeps the version it replaces (the last ten), in Backup/ next to the file.</div>
          )}
          {file && list && list.length > 0 && (
            <div className="fd-list vd-list">
              {list.map((v) => (
                <button
                  key={v.path}
                  className={`fd-item vd-item${selected === v.path ? " is-selected" : ""}`}
                  title={v.path}
                  onClick={() => setSelected(v.path)}
                  onDoubleClick={() => void restore(v.path)}
                >
                  <ProjectThumb rows={v.summary?.thumbnail ?? []} width={72} height={28} />
                  <span className="fd-name">{when(v.at * 1000, { seconds: true })}</span>
                  <span className="fd-path">{v.summary ? describeSummary(v.summary) : "cannot be read"}</span>
                </button>
              ))}
            </div>
          )}
          {dirty && selected && <div className="fd-dir">Your unsaved changes are autosaved first (File › Open › Autosaves).</div>}
          {error && <div className="fd-error">{error}</div>}
        </div>
        <div className="fd-foot">
          <button onClick={close}>Cancel</button>
          <button className="on" disabled={busy || !selected} onClick={() => selected && void restore(selected)}>
            Restore
          </button>
        </div>
      </div>
    </div>
  );
}
