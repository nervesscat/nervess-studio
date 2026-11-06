import { api } from "../../api/client";
import { useStudio } from "../../store";

const st = useStudio.getState;
const fail = (e: unknown) => st().setError(e instanceof Error ? e.message : String(e));

/** File → New project (asks first when the current one has unsaved changes). */
export function newProject() {
  const dirty = st().project?.file?.dirty;
  if (dirty && !confirm("Start a new project? The current one has unsaved changes (they are autosaved).")) return;
  return api.files.new().catch(fail);
}

/** File → Import: opens the file picker of the File menu (it lives there, always mounted). */
export function openImport() {
  document.querySelector<HTMLInputElement>("input.fm-import")?.click();
}
