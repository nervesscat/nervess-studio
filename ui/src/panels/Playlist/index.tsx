import { useStudio } from "../../store";

/** Playlist panel. Placeholder: build it out in this folder. */
export function Playlist() {
  const project = useStudio((s) => s.project);
  return (
    <div className="panel">
      <div className="panel-title">Playlist</div>
      {!project && <div className="muted">Connecting to the studio…</div>}
    </div>
  );
}
