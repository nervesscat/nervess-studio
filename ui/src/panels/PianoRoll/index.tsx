import { useStudio } from "../../store";

/** PianoRoll panel. Placeholder: build it out in this folder. */
export function PianoRoll() {
  const project = useStudio((s) => s.project);
  return (
    <div className="panel">
      <div className="panel-title">PianoRoll</div>
      {!project && <div className="muted">Connecting to the studio…</div>}
    </div>
  );
}
