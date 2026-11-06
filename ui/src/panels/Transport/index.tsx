import { useStudio } from "../../store";

/** TransportBar panel. Placeholder: build it out in this folder. */
export function TransportBar() {
  const project = useStudio((s) => s.project);
  return (
    <div className="panel">
      <div className="panel-title">TransportBar</div>
      {!project && <div className="muted">Connecting to the studio…</div>}
    </div>
  );
}
