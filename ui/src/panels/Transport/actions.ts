import { api } from "../../api/client";
import { useStudio } from "../../store";
import { askConfirm } from "../../overlays/questions";

const st = useStudio.getState;
const fail = (e: unknown) => st().setError(e instanceof Error ? e.message : String(e));

/** File → New project (asks first when the current one has unsaved changes). */
export async function newProject() {
  const dirty = st().project?.file?.dirty;
  if (dirty && !(await askConfirm("Start a new project?", "New project", { hint: "The current one has unsaved changes. They are autosaved." }))) return;
  return api.files.new().catch(fail);
}

/** File → Import: opens the transport's hidden file picker (ImportInput, always mounted). */
export function openImport() {
  document.querySelector<HTMLInputElement>("input.fm-import")?.click();
}
