import { useEffect, useRef } from "react";
import { toast } from "../../overlays/toasts";
import { useExportJob } from "../../panels/Export/job";
import { useStudio } from "../../store";

/**
 * An export whose dialog is hidden: how far it is, and a message when it is done or failed. A click
 * on either shows the dialog again.
 */
export function ExportStatus() {
  const { phase, progress, files } = useExportJob();
  const hidden = useStudio((s) => s.dialog !== "export");
  const show = () => useStudio.getState().setDialog("export");
  const before = useRef(phase);
  useEffect(() => {
    const was = before.current;
    before.current = phase;
    if (!hidden || was !== "running") return;
    if (phase === "done") toast(files.length === 1 ? "The export is done" : `The export is done: ${files.length} files`, "success", { label: "Show", run: show });
    if (phase === "failed") toast("The export failed", "error", { label: "Show", run: show });
  }, [phase, hidden, files]);

  if (!hidden || (phase !== "running" && phase !== "starting")) return null;
  const percent = progress ? Math.round(progress.fraction * 100) : 0;
  return (
    <button className="status-seg status-export" title="Show the export" onClick={show}>
      Exporting <b>{percent}%</b>
    </button>
  );
}
