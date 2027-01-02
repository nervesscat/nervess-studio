import { toast } from "../../overlays/toasts";
import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { Template } from "../../api/types";
import { useStudio } from "../../store";
import { parseTags } from "../Presets/model";
import { DialogClose, FormOverlay } from "../../components";
import { askConfirm } from "../../overlays/questions";
import { useNameSelected } from "../../lib/useNameSelected";

/** File > Save as template: the open project becomes a template that new projects (and the
 * start page) start from. Without "keep the clips" only tracks, devices and the mix are kept. */
export function SaveTemplateDialog() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const projectName = useStudio((s) => s.project?.name ?? "");
  const projectGenre = useStudio((s) => (s.project as { info?: { genre?: string } } | null)?.info?.genre ?? "");
  const [name, setName] = useState("");
  const [genre, setGenre] = useState("");
  const [description, setDescription] = useState("");
  const [tags, setTags] = useState("");
  const [keepClips, setKeepClips] = useState(false);
  const [existing, setExisting] = useState<Template[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const field = useNameSelected(dialog === "saveTemplate", name, projectName);

  useEffect(() => {
    if (dialog !== "saveTemplate") return;
    setName(projectName);
    setGenre(projectGenre);
    setDescription("");
    setTags("");
    setKeepClips(false);
    setError(null);
    api.templates.list().then(setExisting, () => setExisting([]));
  }, [dialog, projectName, projectGenre]);

  if (dialog !== "saveTemplate") return null;
  const close = () => setDialog(null);
  const clash = existing.find((t) => t.name.toLowerCase() === name.trim().toLowerCase());

  const save = async () => {
    if (!name.trim()) return;
    if (clash?.builtin) return setError(`"${clash.name}" is a built-in template: pick another name.`);
    if (clash && !(await askConfirm(`Replace your template “${clash.name}”?`, "Replace"))) return;
    setBusy(true);
    setError(null);
    try {
      await api.templates.save({
        name: name.trim(),
        genre: genre.trim(),
        description: description.trim(),
        tags: parseTags(tags),
        keep_clips: keepClips,
        overwrite: !!clash,
      });
      useStudio.getState().note("template_saved", { name: name.trim(), keep_clips: keepClips });
      toast(`Saved the template “${name.trim()}”: start a song from it on the start page`, "success");
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <FormOverlay onClose={close}>
      <div
        className="fd"
        role="dialog"
        aria-label="Save as template"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <div className="help-head">
          Save as template
          <DialogClose onClose={close} />
        </div>
        <div className="fd-body">
          <label className="fd-path-row">
            <span>Name</span>
            <input ref={field} autoFocus value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void save()} />
          </label>
          <label className="fd-path-row">
            <span>Genre</span>
            <input value={genre} placeholder="House, Techno…" onChange={(e) => setGenre(e.target.value)} />
          </label>
          <label className="fd-path-row">
            <span>Tags</span>
            <input value={tags} placeholder="comma separated" onChange={(e) => setTags(e.target.value)} />
          </label>
          <label className="fd-path-row">
            <span>About</span>
            <input value={description} placeholder="What it is for" onChange={(e) => setDescription(e.target.value)} />
          </label>
          <label className="fd-check">
            <input type="checkbox" checked={keepClips} onChange={(e) => setKeepClips(e.target.checked)} />
            <span>Keep the clips (otherwise tracks, devices and the mix only)</span>
          </label>
          {clash && !clash.builtin && <div className="fd-dir">Replaces your template “{clash.name}”.</div>}
          {error && <div className="fd-error">{error}</div>}
        </div>
        <div className="fd-foot">
          <button onClick={close}>Cancel</button>
          <button className="on" disabled={busy || !name.trim()} onClick={() => void save()}>
            Save template
          </button>
        </div>
      </div>
    </FormOverlay>
  );
}
