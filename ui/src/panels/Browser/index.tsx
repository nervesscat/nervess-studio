import { useStudio } from "../../store";

/** Browser panel. Placeholder: build it out in this folder. */
export function Browser() {
  const project = useStudio((s) => s.project);
  return (
    <div className="panel">
      <div className="panel-title">Browser</div>
      {!project && <div className="muted">Connecting to the studio…</div>}
    </div>
  );
}
