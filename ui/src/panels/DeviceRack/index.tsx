import { useStudio } from "../../store";

/** DeviceRack panel. Placeholder: build it out in this folder. */
export function DeviceRack() {
  const project = useStudio((s) => s.project);
  return (
    <div className="panel">
      <div className="panel-title">DeviceRack</div>
      {!project && <div className="muted">Connecting to the studio…</div>}
    </div>
  );
}
