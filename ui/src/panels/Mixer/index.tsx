import { useStudio } from "../../store";

/** Mixer panel. Placeholder: build it out in this folder. */
export function Mixer() {
  const project = useStudio((s) => s.project);
  return (
    <div className="panel">
      <div className="panel-title">Mixer</div>
      {!project && <div className="muted">Connecting to the studio…</div>}
    </div>
  );
}
