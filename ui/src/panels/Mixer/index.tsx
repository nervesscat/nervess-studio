import { useLayoutEffect, useRef, useState } from "react";
import type { Command, Id, Project } from "../../api/types";
import { Toggle, useShared } from "../../components";
import { useShortcuts, type Shortcut } from "../../shortcuts";
import { useStudio } from "../../store";
import {
  armToggleCommand,
  clearCommands,
  type ClickMode,
  dropIndex,
  isAudible,
  loadNarrow,
  muteCommands,
  outputCommand,
  outputOf,
  outputTargets,
  saveNarrow,
  soloCommands,
  splitReturns,
  unityCommand,
  volumeNudgeCommand,
} from "./helpers";
import { MasterSection } from "./MasterSection";
import { Strip } from "./Strip";
import "./mixer.css";
import { Connecting } from "../../components/EmptyState";

/** Space the strip uses above and below the fader (colour, name, inserts, pan, buttons, peak, the
 * output selector, the gaps between them, its padding and the fader cap that overhangs the
 * track). Measured; when it is wrong the strips no longer fit the panel and it scrolls. */
const STRIP_CHROME = 246;
/** The sends box, when there are returns to send to. */
const SENDS_H = 66;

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
  const note = useStudio((s) => s.note);
  const select = useStudio((s) => s.select);
  const [body, height] = useHeight<HTMLDivElement>();
  const [narrow, setNarrowState] = useState(loadNarrow);
  const setNarrow = (on: boolean) => {
    setNarrowState(on);
    saveNarrow(on);
  };
  const [peakReset, setPeakReset] = useState(0);
  const split = splitReturns(project?.tracks ?? []);
  const returnList = useShared(split.returns.map((r) => ({ id: r.id, name: r.name })));
  const faderHeight = Math.max(80, Math.min(320, height - STRIP_CHROME - (returnList.length ? SENDS_H : 0)));

  const anySolo = !!project?.tracks.some((t) => t.solo);

  const solo = (p: Project, track: Id, mode: ClickMode) => {
    const cmds = soloCommands(p, track, mode);
    void run(...cmds);
    // Soloing a track on is listening to it: a taste signal.
    if (cmds.some((c) => c.track === track && c.solo === true)) note("solo_listen", { track });
  };

  const addTrack = (kind: "instrument" | "audio" | "return") => {
    if (!project) return;
    const n = project.tracks.filter((t) => t.kind === kind).length + 1;
    const name = kind === "return" ? `Return ${String.fromCharCode(64 + Math.min(26, n))}` : `${kind === "audio" ? "Audio" : "Track"} ${n}`;
    const cmd: Command = { type: "add_track", name, kind, color: null, index: null };
    void run(cmd).then((created) => {
      const id = created[0]?.[0];
      if (id !== undefined) select({ selectedTrack: id });
    });
  };

  const step = (dir: number) => {
    if (!project?.tracks.length) return;
    const i = project.tracks.findIndex((t) => t.id === selectedTrack);
    const next = project.tracks[Math.min(project.tracks.length - 1, Math.max(0, i < 0 ? 0 : i + dir))];
    select({ selectedTrack: next.id });
  };

  /** Runs a command for the selected track, if there is one and it means a change. */
  const onSelected = (make: (p: Project, track: Id) => Command | null) => {
    if (!project || selectedTrack === null) return;
    const cmd = make(project, selectedTrack);
    if (cmd) void run(cmd);
  };
  const nudge = (by: number) => onSelected((p, t) => volumeNudgeCommand(p, t, by));
  const clearAll = (what: "solo" | "mute") => {
    const cmds = project ? clearCommands(project, what) : [];
    if (cmds.length) void run(...cmds);
  };

  const shortcuts: Shortcut[] = (
    [
      { keys: "M", label: "Mute the selected track", run: () => project && selectedTrack !== null && void run(...muteCommands(project, selectedTrack, "single")) },
      { keys: "S", label: "Solo the selected track", run: () => project && selectedTrack !== null && solo(project, selectedTrack, "single") },
      { keys: "ArrowLeft", label: "Previous track", repeat: true, run: () => step(-1) },
      { keys: "ArrowRight", label: "Next track", repeat: true, run: () => step(1) },
      // One run per press: each nudge is its own undo step.
      { keys: "ArrowUp", label: "Fader up 1 dB", repeat: true, run: () => nudge(1) },
      { keys: "ArrowDown", label: "Fader down 1 dB", repeat: true, run: () => nudge(-1) },
      { keys: "Shift+ArrowUp", label: "Fader up 0.1 dB", repeat: true, run: () => nudge(0.1) },
      { keys: "Shift+ArrowDown", label: "Fader down 0.1 dB", repeat: true, run: () => nudge(-0.1) },
      { keys: "0", label: "Fader to unity (0 dB)", run: () => onSelected(unityCommand) },
      { keys: "A", label: "Arm the selected track", run: () => onSelected(armToggleCommand) },
      { keys: "Shift+S", label: "Clear every solo", run: () => clearAll("solo") },
      { keys: "Shift+M", label: "Clear every mute", run: () => clearAll("mute") },
    ] as Shortcut[]
  ).map((s) => ({ ...s, group: "Mixer" }));
  useShortcuts("mixer", shortcuts);

  return (
    <div className="panel mixer" tabIndex={0}>
      <div className="mx-head">
        <button className="mx-head-btn" title="Add an instrument track" onClick={() => addTrack("instrument")}>
          + Instrument
        </button>
        <button className="mx-head-btn" title="Add an audio track" onClick={() => addTrack("audio")}>
          + Audio
        </button>
        <button className="mx-head-btn" title="Add a return bus: an effect chain other tracks send to" onClick={() => addTrack("return")}>
          + Return
        </button>
        <span className="mx-fill" />
        <Toggle on={narrow} onChange={setNarrow} label="Narrow" wide title="Narrow strips (remembered)" />
        <button className="mx-head-btn" title="Reset every peak readout" onClick={() => setPeakReset((n) => n + 1)}>
          Reset peaks
        </button>
      </div>
      <div className="mx-body" ref={body}>
        {!project ? (
          <Connecting />
        ) : (
          <>
            <div className="mx-tracks">
              {project.tracks.length === 0 && <div className="muted">No tracks yet.</div>}
              {[...split.tracks, ...split.returns].map((t, i) => (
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
                  isReturn={t.kind === "return"}
                  monitorTrack={t}
                  sends={t.sends}
                  returns={t.kind === "return" ? undefined : returnList}
                  firstReturn={t.kind === "return" && i === split.tracks.length}
                  alignSends={returnList.length > 0}
                  silent={!isAudible(t, anySolo)}
                  selected={selectedTrack === t.id}
                  narrow={narrow}
                  faderHeight={faderHeight}
                  peakReset={peakReset}
                  output={{
                    group: outputOf(project.tracks, t.id),
                    targets: outputTargets(project.tracks, t.id).map((g) => ({ id: g.id, name: g.name })),
                  }}
                  onOutput={(group) => {
                    const cmd = outputCommand(project.tracks, t.id, group);
                    if (cmd) void run(cmd);
                  }}
                  onMute={(mode) => void run(...muteCommands(project, t.id, mode))}
                  onSolo={(mode) => solo(project, t.id, mode)}
                  onDropStrip={(dragged, after) => {
                    const index = dropIndex(
                      project.tracks.map((x) => x.id),
                      dragged,
                      t.id,
                      after,
                    );
                    if (index !== null) void run({ type: "move_track", track: dragged, index });
                  }}
                />
              ))}
            </div>
            <MasterSection />
            <Strip
              track={null}
              alignSends={returnList.length > 0}
              name="Master"
              color="var(--accent)"
              bus={project.master}
              selected={false}
              narrow={false}
              faderHeight={faderHeight}
              peakReset={peakReset}
            />
          </>
        )}
      </div>
    </div>
  );
}
