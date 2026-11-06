import { useStudio } from "../store";

/** One line at the bottom: connection, what is selected, and the hint of the moment. */
export function StatusBar() {
  const connected = useStudio((s) => s.connected);
  const project = useStudio((s) => s.project);
  const selectedClips = useStudio((s) => s.selectedClips.length);
  const trackId = useStudio((s) => s.selectedTrack);
  const track = project?.tracks.find((t) => t.id === trackId);
  return (
    <footer className="status-bar">
      <span className={`dot ${connected ? "ok" : "off"}`} />
      <span>{connected ? "Connected" : "Offline: reconnecting…"}</span>
      {project && (
        <span className="status-dim">
          {project.tracks.length} tracks · {project.clips.length} clips
        </span>
      )}
      {track && <span>Track: {track.name}</span>}
      {selectedClips > 0 && <span>{selectedClips} clip{selectedClips > 1 ? "s" : ""} selected</span>}
      <span className="tabbar-fill" />
      <span className="status-dim">F1 shortcuts</span>
    </footer>
  );
}
