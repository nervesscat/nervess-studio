import { api } from "../../api/client";
import { useStudio } from "../../store";
import { askWhich } from "../../overlays/questions";

const st = useStudio.getState;
const fail = (e: unknown) => st().setError(e instanceof Error ? e.message : String(e));

/**
 * Before another song takes the place of the open one: its unsaved changes can be saved first.
 * False when the person stays (or has to say where to save it: Save as opens).
 */
export async function leaveSong(): Promise<boolean> {
  const { project } = st();
  if (!project?.file?.dirty) return true;
  const named = !!project.file.path;
  // No file yet: where it goes is asked first, and the song stays open.
  const how = await askWhich(
    `Save the changes to “${project.name}”?`,
    named ? "Save" : "Save as…",
    "Don't save",
    "Without saving, they stay in an autosave: File › Unsaved work and autosave.",
  );
  if (how !== "yes") return how === "other";
  if (!named) {
    st().setDialog("saveAs");
    return false;
  }
  return api.files.save().then(
    () => true,
    (e) => {
      fail(e);
      return false;
    },
  );
}

/** File → New project. */
export async function newProject() {
  if (!(await leaveSong())) return;
  return api.files.new().catch(fail);
}

/** File → Import: opens the transport's hidden file picker (ImportInput, always mounted). */
export function openImport() {
  document.querySelector<HTMLInputElement>("input.fm-import")?.click();
}
