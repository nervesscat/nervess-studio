import { useLayoutEffect, useRef, useState } from "react";
import { useStudio } from "../../store";
import { isAudible, muteCommands, soloCommands } from "./helpers";
import { Strip } from "./Strip";
import "./mixer.css";

/** Space the strip uses above and below the fader (name, inserts, pan, buttons, readout). */
const STRIP_CHROME = 196;

/** Height available to an element, tracked as it resizes. */
function useHeight<T extends HTMLElement>(): [React.RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [h, setH] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setH(el.clientHeight));
    ro.observe(el);
    setH(el.clientHeight);
    return () => ro.disconnect();
  }, []);
  return [ref, h];
}

/** The mixer: one strip per track, master pinned on the right. */
export function Mixer() {
  const project = useStudio((s) => s.project);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const run = useStudio((s) => s.run);
  const [body, height] = useHeight<HTMLDivElement>();
  const faderHeight = Math.max(80, Math.min(320, height - STRIP_CHROME));

  const anySolo = !!project?.tracks.some((t) => t.solo);

  return (
    <div className="panel mixer">
      <div className="panel-title">Mixer</div>
      <div className="mx-body" ref={body}>
        {!project ? (
          <div className="muted">Connecting to the studio…</div>
        ) : (
          <>
            <div className="mx-tracks">
              {project.tracks.length === 0 && <div className="muted">No tracks yet.</div>}
              {project.tracks.map((t) => (
                <Strip
                  key={t.id}
                  track={t.id}
                  name={t.name}
                  color={t.color}
                  bus={t.bus}
                  instrument={t.instrument}
                  mute={t.mute}
                  solo={t.solo}
                  armed={t.armed}
                  silent={!isAudible(t, anySolo)}
                  selected={selectedTrack === t.id}
                  faderHeight={faderHeight}
                  onMute={(ex) => void run(...muteCommands(project, t.id, ex))}
                  onSolo={(ex) => void run(...soloCommands(project, t.id, ex))}
                />
              ))}
            </div>
            <Strip track={null} name="Master" color="var(--accent)" bus={project.master} selected={false} faderHeight={faderHeight} />
          </>
        )}
      </div>
    </div>
  );
}
