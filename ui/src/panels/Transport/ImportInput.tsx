import { importFiles } from "../../lib/files";
import { beatsPerBar, snapTo } from "../../lib/time";
import { currentBeat, useStudio } from "../../store";

/** The hidden file picker File → Import opens (`openImport`): always mounted with the transport. */
export function ImportInput() {
  return (
    <input
      className="fm-import"
      type="file"
      accept=".mid,.midi,audio/midi,.wav,audio/wav,.dawproject,.flp,.als,.rpp,.musicxml,.mxl"
      multiple
      hidden
      onChange={(e) => {
        const files = [...(e.target.files ?? [])];
        e.target.value = "";
        const st = useStudio.getState();
        const p = st.project;
        // At the bar of the playhead (the file's tempo is taken into an empty project at 0).
        const at = p ? snapTo(currentBeat(), beatsPerBar(p.time_signature), "floor") : 0;
        const track = p?.tracks.find((t) => t.id === st.selectedTrack) ?? null;
        if (files.length) void importFiles(files, { midiAt: at, audioAt: at, track });
      }}
    />
  );
}
