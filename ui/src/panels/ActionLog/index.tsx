import { useStudio } from "../../store";

/** ActionLog panel. Placeholder: build it out in this folder. */
export function ActionLog() {
  const project = useStudio((s) => s.project);
  return (
    <div className="panel">
      <div className="panel-title">ActionLog</div>
      {!project && <div className="muted">Connecting to the studio…</div>}
    </div>
  );
}
