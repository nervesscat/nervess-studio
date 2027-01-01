import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { Command, ProjectInfo } from "../../api/types";
import { useStudio } from "../../store";
import { EMPTY_INFO, infoCommand, parseTags } from "./projectInfo";
import { DialogClose, FormOverlay } from "../../components";

/** File > Project info and notes: the song's name, artist, genre, key, tags and free notes.
 * Applying sends one undo step (`set_project_name` and `set_project_info`, only what changed). */
export function ProjectInfoDialog() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const project = useStudio((s) => s.project);
  const [name, setName] = useState("");
  const [info, setInfo] = useState<ProjectInfo>(EMPTY_INFO);
  const [tags, setTags] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (dialog !== "info") return;
    const p = useStudio.getState().project;
    const i = { ...EMPTY_INFO, ...(p?.info ?? {}) };
    setName(p?.name ?? "");
    setInfo(i);
    setTags(i.tags.join(", "));
    setError(null);
  }, [dialog]);

  if (dialog !== "info" || !project) return null;
  const close = () => setDialog(null);
  const before = { ...EMPTY_INFO, ...(project.info ?? {}) };

  const apply = async () => {
    const commands: Command[] = [];
    if (name.trim() && name.trim() !== project.name) commands.push({ type: "set_project_name", name: name.trim() });
    const c = infoCommand(before, { ...info, tags: parseTags(tags) });
    if (c) commands.push(c);
    if (commands.length === 0) return close();
    setBusy(true);
    setError(null);
    try {
      await api.execute(commands);
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const field = (label: string, key: "artist" | "genre" | "key", placeholder: string) => (
    <label className="pi-row">
      <span>{label}</span>
      <input value={info[key]} placeholder={placeholder} maxLength={200} onChange={(e) => setInfo({ ...info, [key]: e.target.value })} />
    </label>
  );

  return (
    <FormOverlay onClose={close}>
      <div
        className="fd"
        role="dialog"
        aria-label="Project info"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) void apply();
        }}
      >
        <div className="help-head">
          Project info and notes
          <DialogClose onClose={close} />
        </div>
        <div className="fd-body">
          <label className="pi-row">
            <span>Name</span>
            <input autoFocus value={name} onChange={(e) => setName(e.target.value)} />
          </label>
          {field("Artist", "artist", "Who made it")}
          {field("Genre", "genre", "e.g. Lo-fi")}
          {field("Key", "key", "e.g. F minor")}
          <label className="pi-row">
            <span>Tags</span>
            <input value={tags} placeholder="comma, separated" onChange={(e) => setTags(e.target.value)} />
          </label>
          <div className="pi-meta muted">
            <span>
              {Math.round(project.tempo_bpm * 100) / 100} bpm · {project.time_signature[0]}/{project.time_signature[1]} · {project.tracks.length} track{project.tracks.length === 1 ? "" : "s"} ·
            </span>
            {project.file?.path ? (
              <span className="fd-path" title={project.file.path}>
                {project.file.path}
              </span>
            ) : (
              <span>not saved yet</span>
            )}
          </div>
          <label className="pi-notes">
            <span>Notes</span>
            <textarea
              value={info.notes}
              rows={9}
              placeholder="Ideas, lyrics, things to fix…"
              onChange={(e) => setInfo({ ...info, notes: e.target.value })}
            />
          </label>
          {error && <div className="fd-error">{error}</div>}
        </div>
        <div className="fd-foot">
          <button onClick={close}>Cancel</button>
          <button className="on" disabled={busy} onClick={() => void apply()} title="Ctrl+Enter">
            Apply
          </button>
        </div>
      </div>
    </FormOverlay>
  );
}
