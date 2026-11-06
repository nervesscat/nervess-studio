import { useEffect, useMemo, useState } from "react";
import { api } from "../../api/client";
import type { SampleEntry } from "../../api/types";
import { beatsPerBar, snapTo } from "../../lib/time";
import { currentBeat, useStudio } from "../../store";
import { filterSamples, formatSeconds, placeSample, setSamplePayload } from "./samples";

/** The samples the studio holds: double-click places one at the playhead, or drag it to a lane. */
export function Samples({ query }: { query: string }) {
  const [list, setList] = useState<SampleEntry[] | null>(null);
  const [open, setOpen] = useState(true);
  const [cursor, setCursor] = useState<string | null>(null);
  // Importing a sample changes the project, so refresh with it.
  const revision = useStudio((s) => s.project?.revision ?? 0);
  useEffect(() => {
    let live = true;
    api
      .samples()
      .then((l) => live && setList(l))
      .catch(() => live && setList([]));
    return () => {
      live = false;
    };
  }, [revision]);

  const shown = useMemo(() => filterSamples(list ?? [], query), [list, query]);
  if (list === null || (query && shown.length === 0)) return null;

  const place = (s: SampleEntry) => {
    const st = useStudio.getState();
    const track = st.project?.tracks.find((t) => t.id === st.selectedTrack) ?? null;
    const bar = beatsPerBar(st.project?.time_signature ?? [4, 4]);
    void placeSample(s, snapTo(currentBeat(), bar, "floor"), track);
  };

  return (
    <div className="br-samples" data-testid="browser-samples">
      <div className="br-row br-section" onClick={() => setOpen(!open)}>
        <span className={`br-caret${open ? " open" : ""}`}>▸</span>
        <span className="br-label">Samples</span>
        <span className="br-count">{shown.length}</span>
      </div>
      {open && list.length === 0 && <div className="br-empty">Import a WAV (Ctrl+I, or drop it on the playlist) and it shows up here.</div>}
      {open &&
        shown.map((s) => (
          <div
            key={s.path}
            className={`br-row br-sample${s.path === cursor ? " is-cursor" : ""}`}
            style={{ paddingLeft: 16 }}
            draggable
            onDragStart={(e) => setSamplePayload(e.dataTransfer, s)}
            onClick={() => setCursor(s.path)}
            onDoubleClick={() => place(s)}
            title={`${s.name}: ${s.channels === 1 ? "mono" : "stereo"}, ${s.sample_rate / 1000} kHz, ${s.bits_per_sample}-bit\nDouble-click: place at the playhead (on the selected audio track, else a new one). Drag onto a lane.`}
          >
            <span className="br-icon sample">♒</span>
            <span className="br-label">{s.name}</span>
            <span className="br-count">{formatSeconds(s.seconds)}</span>
          </div>
        ))}
    </div>
  );
}
