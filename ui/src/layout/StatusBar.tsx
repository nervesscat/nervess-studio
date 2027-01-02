import { ExportStatus } from "./status/ExportStatus";
import { WorkspaceSwitcher } from "./WorkspaceSwitcher";
import { formatCombo } from "../shortcuts";
import { useStudio } from "../store";
import { cpuBand, formatCpu } from "../panels/Transport/cpu";
import { describeOutput, diskLevel, formatBuffer, formatBytes, formatRate, SAVE_LABEL, saveState } from "./status/format";
import { useStatusInfo } from "./status/useStatusInfo";
import { autosavedLabel, useAutosaved } from "./status/useAutosaved";
import { useHoverHint } from "./status/hint";
import { MidiLed } from "./status/MidiLed";
import { ProfileSelect } from "./status/ProfileSelect";
import "./status/status.css";

const count = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;

/**
 * One line at the bottom: connection and what is selected on the left (or, while the pointer is
 * over something with a `data-hint`, what it does); on the right the save
 * state, the room left on the projects drive, the audio format and buffer, DSP load and
 * dropouts, then the hints.
 */
export function StatusBar() {
  const connected = useStudio((s) => s.connected);
  const project = useStudio((s) => s.project);
  const selectedClips = useStudio((s) => s.selectedClips.length);
  const trackId = useStudio((s) => s.selectedTrack);
  const track = project?.tracks.find((t) => t.id === trackId);
  const setUi = useStudio((s) => s.setUi);
  const setDialog = useStudio((s) => s.setDialog);
  const saveProject = useStudio((s) => s.saveProject);
  const { audio, disk } = useStatusInfo();
  const save = saveState(project?.file);
  const autosaved = useAutosaved(!!project?.file?.dirty);
  const level = diskLevel(disk);
  const hint = useHoverHint();
  return (
    <footer className="status-bar">
      {connected || !project ? (
        <>
          <span className={`dot ${connected ? "ok" : "off"}`} title={connected ? "Connected" : undefined} />
          {/* Its room goes to the hint: the dot still says it. */}
          {!(hint && connected) && <span>{connected ? "Connected" : "Offline: reconnecting…"}</span>}
        </>
      ) : (
        // The song still shows, and looks as if it could be worked on: say that it cannot.
        <span className="status-offline" role="alert">
          Offline: reconnecting… Changes are not kept until then.
        </span>
      )}
      {hint ? (
        // What the thing under the pointer does, in place of the counts while it is there.
        <span className="status-info" aria-live="off">
          {hint}
        </span>
      ) : (
        <>
          {project && (
            <span className="status-dim status-fixed">
              {count(project.tracks.length, "track")} · {count(project.clips.length, "clip")}
            </span>
          )}
          {track && <span className="status-track" title={track.name}>Track: {track.name}</span>}
          {selectedClips > 0 && <span className="status-fixed">{count(selectedClips, "clip")} selected</span>}
        </>
      )}
      <span className="tabbar-fill" />
      <ExportStatus />
      {project && (
        <button
          className={`status-seg status-save is-${save}`}
          title={
            save === "saved"
              ? `Saved to ${project.file?.path}`
              : `${SAVE_LABEL[save]}${autosaved ? ` (${autosavedLabel(autosaved)})` : ""}: click to save (${formatCombo("Ctrl+S")})`
          }
          onClick={() => void saveProject()}
        >
          <span className="status-led" />
          {SAVE_LABEL[save]}
          {save !== "saved" && autosaved && <span className="status-dim"> · {autosavedLabel(autosaved)}</span>}
        </button>
      )}
      {disk && disk.free_bytes !== null && (
        <span className={`status-seg is-disk-${level}`} title={`Free on the drive of ${disk.path}${disk.total_bytes ? ` (of ${formatBytes(disk.total_bytes)})` : ""}`}>
          Disk <b>{formatBytes(disk.free_bytes)}</b> free
        </span>
      )}
      {audio && (
        <span className="status-seg status-audio" title={describeOutput(audio)}>
          {audio.device ? "" : "Silent · "}
          <b>{formatRate(audio.sample_rate)}</b> · {formatBuffer(audio.block_frames, audio.sample_rate)}
        </span>
      )}
      <ProfileSelect />
      <MidiLed />
      {audio && (
        <span className={`status-seg is-cpu-${cpuBand(audio.cpu_load)}`} title="DSP load: render time against the audio deadline">
          CPU <b>{formatCpu(audio.cpu_load)}</b>
        </span>
      )}
      {audio && (
        <span className={`status-seg${audio.xruns > 0 ? " is-xruns" : ""}`} title="Dropouts (buffer under/overruns) since the output opened">
          Xruns <b>{audio.xruns}</b>
        </span>
      )}
      <button className="status-hint" title="Keyboard map" onClick={() => setUi({ helpOpen: true })}>
        <kbd>F1</kbd> shortcuts
      </button>
      <span className="status-dim">·</span>
      <button className="status-hint" title="Command palette" onClick={() => setDialog("palette")}>
        <kbd>{formatCombo("Ctrl+K")}</kbd> palette
      </button>
      <WorkspaceSwitcher />
    </footer>
  );
}
