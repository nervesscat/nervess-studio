import { api } from "../../api/client";
import type { Track } from "../../api/types";
import { Toggle } from "../../components";
import { useStudio } from "../../store";
import { monitorState } from "./helpers";

/**
 * Input monitoring on an armed audio track's strip: hear the selected audio input through it.
 * The studio has one input, so this is the studio's monitoring switch, shown where it acts.
 */
export function Monitor({ track }: { track: Track }) {
  const io = useStudio((s) => s.io);
  const ioCall = useStudio((s) => s.ioCall);
  const note = useStudio((s) => s.note);
  const state = monitorState(track, io);
  if (state === "hidden") return null;
  return (
    <Toggle
      on={state === "on"}
      label="IN"
      color="var(--ok)"
      disabled={state === "no-input"}
      title={
        state === "no-input"
          ? "Input monitoring: choose an audio input first (Input tab)"
          : state === "on"
            ? "Monitoring the audio input through this armed track: click to stop"
            : "Monitor: hear the audio input through this armed track"
      }
      onChange={(on) => {
        void ioCall(() => api.io.setMonitoring(on));
        note("monitor", { track: track.id, on });
      }}
    />
  );
}
