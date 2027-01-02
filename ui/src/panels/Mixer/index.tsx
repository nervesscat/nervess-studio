import { useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { silencedTracks } from "../Playlist/groups";
import type { Command, Id, PanLaw, Project } from "../../api/types";
import { Select, Toggle, useShared } from "../../components";
import { useShortcuts } from "../../shortcuts";
import { renameTrack } from "../Playlist/renameSelected";
import { bindKeys, MIXER_KEYS } from "../../shortcuts/keymap";
import { useStudio } from "../../store";
import {
  armToggleCommand,
  clearCommands,
  type ClickMode,
  dropIndex,
  loadNarrow,
  muteCommands,
  outputCommand,
  outputOf,
  outputTargets,
  saveNarrow,
  sendTargets,
  splitReturns,
  unityCommand,
  volumeNudgeCommand,
} from "./helpers";
import { MasterSection } from "./MasterSection";
import { addVcaCommand, clearSoloCommands, linkedMuteCommands, linkedSoloCommands, linkedVolumeCommands, PAN_LAWS, spillTracks } from "./console";
import { loadMeterMode, METER_MODES, saveMeterMode, type MeterMode } from "./meterModes";
import { sceneKeys, Scenes } from "./Scenes";
import { Strip } from "./Strip";
import { memberCount, visibleStrips } from "./fold";
import { VcaStrip } from "./VcaStrip";
import { hiddenCount, loadView, saveView, viewTracks, type MixerView } from "./views";
import "./mixer.css";
import { Connecting, EmptyState } from "../../components/EmptyState";
import { usePressed } from "../../lib/usePressed";

/** Space the strip uses above and below the fader (colour, name, inserts, pan, strip stages, buttons, peak, the
 * output selector, the gaps between them, its padding and the fader cap that overhangs the track). Measured; when it is
 * wrong the strips no longer fit the panel and it scrolls. */
/** The console row (trim, polarity, width, link, VCA) with its gap. */
const CONSOLE_ROW = 40;
/** The output selector under the fader, with its gap. */
const OUTPUT_ROW = 20;
const STRIP_CHROME = 252 + CONSOLE_ROW + OUTPUT_ROW;
/** What stands over and under the fader in a short pane: colour, name, buttons, peak, readout. */
const SHORT_CHROME = 98;
/** The pan knob with its gap. */
const PAN_H = 46;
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
  const tracksBox = useRef<HTMLDivElement>(null);
  const masterBox = useRef<HTMLDivElement>(null);
  const moved = useRef<HTMLDivElement | null>(null);
  /** One of the two was scrolled up or down: take the other along, and leave it at that. */
  const scrollAlong = (from: RefObject<HTMLDivElement | null>, to: RefObject<HTMLDivElement | null>) => {
    if (!from.current || !to.current) return;
    if (moved.current === from.current) {
      moved.current = null;
      return;
    }
    const was = to.current.scrollTop;
    to.current.scrollTop = from.current.scrollTop;
    if (to.current.scrollTop !== was) moved.current = to.current;
  };
  const [narrow, setNarrowState] = useState(loadNarrow);
  const setNarrow = (on: boolean) => {
    setNarrowState(on);
    saveNarrow(on);
  };
  const [meterMode, setMeterModeState] = useState<MeterMode>(loadMeterMode);
  const setMeterMode = (m: MeterMode) => {
    setMeterModeState(m);
    saveMeterMode(m);
  };
  const [peakReset, setPeakReset] = useState(0);
  // Folding a group (here or in the playlist) hides the strips of the tracks inside it.
  const collapsedGroups = useStudio((s) => s.ui.collapsedGroups);
  const setUi = useStudio((s) => s.setUi);
  const toggleFold = (group: Id) =>
    setUi({ collapsedGroups: collapsedGroups.includes(group) ? collapsedGroups.filter((g) => g !== group) : [...collapsedGroups, group] });
  // Spill: the mixer shows only one VCA's tracks (and the returns), until clicked again.
  const [spill, setSpill] = useState<Id | null>(null);
  const spilled = spill !== null && project?.vcas?.some((v) => v.id === spill) ? spill : null;
  const [view, setViewState] = useState<MixerView>(loadView);
  const setView = (patch: Partial<MixerView>) => {
    const v = { ...view, ...patch };
    setViewState(v);
    saveView(v);
  };
  // Folds hide first, then the view and the spill: each is a filter, so the order only matters for ancestors.
  const split = splitReturns(viewTracks(spillTracks(visibleStrips(project?.tracks ?? [], collapsedGroups), spilled), view));
  const hidden = project ? hiddenCount(project.tracks, project.vcas?.length ?? 0, view) : 0;
  // Sends reach every return, shown or not.
  const returnList = useShared(splitReturns(project?.tracks ?? []).returns.map((r) => ({ id: r.id, name: r.name })));
  // Sends go to returns and to groups (buses); shared so strips only re-render when they change.
  const anySendTarget = returnList.length > 0 || (project?.tracks ?? []).some((t) => t.kind === "group");
  const targets = useShared(Object.fromEntries((project?.tracks ?? []).map((t) => [t.id, sendTargets(project?.tracks ?? [], t.id)])));
  const room = height - STRIP_CHROME - (anySendTarget ? SENDS_H : 0);
  // A short pane (the usual size of the editor area) has no room for the whole strip: the faders
  // stand right under the names, with the pan over them if it fits; the rest follows by scrolling.
  const short = height > 0 && room < 80;
  const shortPan = short && height - SHORT_CHROME - PAN_H >= 100;
  const faderHeight = Math.max(80, Math.min(320, short ? height - SHORT_CHROME - (shortPan ? PAN_H : 0) : room));

  // In a tall pane a VCA's fader stands in line with the others: under them is the output, and what is
  // left of the pane once a fader is as long as it gets (measured, less the room `STRIP_CHROME` spares).
  const underFader = short ? 0 : room - faderHeight - 4;

  // A track selected from elsewhere (the playlist, just added, the arrow keys) brings its strip into view.
  const pressed = usePressed();
  const shown = selectedTrack !== null && split.tracks.concat(split.returns).some((t) => t.id === selectedTrack);
  const showStrip = (selector: string) => {
    const strip = body.current?.querySelector<HTMLElement>(`.mx-tracks ${selector}`);
    const row = strip?.parentElement;
    if (!strip || !row) return;
    const s = strip.getBoundingClientRect();
    const r = row.getBoundingClientRect();
    if (s.left < r.left) row.scrollLeft += s.left - r.left;
    else if (s.right > r.right) row.scrollLeft += s.right - r.right;
  };
  useEffect(() => {
    if (shown && !pressed.current) showStrip(`[data-track-id="${selectedTrack}"]`);
  }, [selectedTrack, shown]);
  // So does a VCA just added: it stands after every track.
  const [newVca, setNewVca] = useState<Id | null>(null);
  const vcaThere = newVca !== null && !!project?.vcas?.some((v) => v.id === newVca);
  useEffect(() => {
    if (vcaThere) showStrip(`[data-vca-id="${newVca}"]`);
  }, [newVca, vcaThere]);

  const silenced = useMemo(() => silencedTracks(project?.tracks ?? [], project?.vcas), [project?.tracks, project?.vcas]);
  const anySolo = !!project?.tracks.some((t) => t.solo);

  const solo = (p: Project, track: Id, mode: ClickMode) => {
    const cmds = linkedSoloCommands(p, track, mode);
    void run(...cmds);
    // Soloing a track on is listening to it: a taste signal.
    if (cmds.some((c) => c.track === track && c.solo === true)) note("solo_listen", { track });
  };

  const addTrack = (kind: "instrument" | "audio" | "return") => {
    if (!project) return;
    const n = project.tracks.filter((t) => t.kind === kind).length + 1;
    const name = kind === "return" ? `Return ${String.fromCharCode(64 + Math.min(26, n))}` : `${kind === "audio" ? "Audio" : "Track"} ${n}`;
    const cmd: Command = { type: "add_track", name, kind, color: null, index: null };
    // What is added is shown, also when its kind was hidden or a VCA's tracks were alone in view.
    setView(kind === "return" ? { returns: true } : { tracks: true });
    setSpill(null);
    void run(cmd).then((created) => {
      const id = created[0]?.[0];
      if (id !== undefined) select({ selectedTrack: id });
    });
  };

  const addVca = () => {
    if (!project) return;
    const on = project.tracks.some((t) => t.id === selectedTrack && t.kind !== "return");
    setView({ vcas: true });
    void run(addVcaCommand(on && selectedTrack !== null ? [selectedTrack] : [])).then((created) => setNewVca(created[0]?.[0] ?? null));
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

  useShortcuts("mixer", [
    ...bindKeys(MIXER_KEYS, {
      "Mute the selected track": () => project && selectedTrack !== null && void run(...muteCommands(project, selectedTrack, "single")),
      "Solo the selected track": () => project && selectedTrack !== null && solo(project, selectedTrack, "single"),
      "Rename the selected track": () => selectedTrack !== null && void renameTrack(selectedTrack),
      "Previous track": () => step(-1),
      "Next track": () => step(1),
      "Store the console as a new scene": () => project && void run({ type: "save_mixer_scene", name: null, scene: null }),
      // One run per press: each nudge is its own undo step.
      "Fader up 1 dB": () => nudge(1),
      "Fader down 1 dB": () => nudge(-1),
      "Fader up 0.1 dB": () => nudge(0.1),
      "Fader down 0.1 dB": () => nudge(-0.1),
      "Fader to unity (0 dB)": () => onSelected(unityCommand),
      "Arm the selected track": () => onSelected(armToggleCommand),
      "Clear every solo": () => clearAll("solo"),
      "Clear every mute": () => clearAll("mute"),
    }),
    // The scenes' own keys (saved by the person), not in the keymap.
    ...sceneKeys(project?.scenes ?? []).map((k) => ({ keys: k.keys, label: k.label, group: "Mixer", run: () => void run(k.command) })),
  ]);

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
        <button
          className="mx-head-btn"
          title="Add a VCA fader (with the selected track on it)"
          onClick={addVca}
        >
          + VCA
        </button>
        <span className="mx-fill" />
        <span className={`mx-views${hidden ? " is-filtered" : ""}`} role="group" aria-label="Show strips" title={hidden ? `${hidden} strip${hidden === 1 ? "" : "s"} hidden` : "Which strips the mixer shows"}>
          <Toggle on={view.tracks} label="Trk" wide title="Show instrument and audio tracks" onChange={(tracks) => setView({ tracks })} />
          <Toggle on={view.groups} label="Grp" wide title="Show group tracks" onChange={(groups) => setView({ groups })} />
          <Toggle on={view.returns} label="Ret" wide title="Show return tracks" onChange={(returns) => setView({ returns })} />
          <Toggle on={view.vcas} label="VCA" wide title="Show VCA faders" onChange={(vcas) => setView({ vcas })} />
        </span>
        <button
          className={`mx-head-btn mx-solo-clear${anySolo ? " is-lit" : ""}`}
          disabled={!anySolo}
          title="Clear every solo (solo-safe tracks stay safe)"
          onClick={() => project && void run(...clearSoloCommands(project))}
        >
          Solo clear
        </button>
        {project && <Scenes project={project} />}
        {project && (
          <Select<PanLaw>
            value={project.pan_law ?? "compensated"}
            options={PAN_LAWS}
            title="Pan law: how every pan knob shares a channel between left and right"
            label="Pan law"
            onChange={(law) => void run({ type: "set_pan_law", law })}
          />
        )}
        <Select
          value={meterMode}
          options={METER_MODES}
          onChange={setMeterMode}
          label="Meter mode"
          title={`Meters: ${METER_MODES.find((m) => m.value === meterMode)?.title ?? ""} (remembered)`}
        />
        <Toggle on={narrow} onChange={setNarrow} label="Narrow" wide title="Narrow strips (remembered)" />
        <button className="mx-head-btn" title="Reset every peak readout" onClick={() => setPeakReset((n) => n + 1)}>
          Reset peaks
        </button>
      </div>
      <div className={`mx-body${short ? " is-short" : ""}${shortPan ? " has-pan" : ""}`} ref={body}>
        {!project ? (
          <Connecting />
        ) : (
          <>
            <div className="mx-tracks" ref={tracksBox} onScroll={() => scrollAlong(tracksBox, masterBox)}>
              {project.tracks.length === 0 && <EmptyState glyph="▤" title="No tracks yet" hint="Add one with the buttons above, or double-click an instrument in the browser: its fader comes here." />}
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
                  automationMode={t.automation_mode}
                  isReturn={t.kind === "return"}
                  monitorTrack={t}
                  sends={t.sends}
                  returns={t.kind === "return" ? undefined : targets[t.id]}
                  firstReturn={t.kind === "return" && i === split.tracks.length}
                  folded={t.kind === "group" ? collapsedGroups.includes(t.id) : undefined}
                  foldCount={t.kind === "group" ? memberCount(project.tracks, t.id) : undefined}
                  onFold={t.kind === "group" ? () => toggleFold(t.id) : undefined}
                  alignSends={anySendTarget}
                  silent={t.mute || silenced.has(t.id)}
                  model={{ track: t, project }}
                  soloSafe={!!t.solo_safe}
                  onSoloSafe={(safe) => void run({ type: "set_track_solo_safe", track: t.id, safe })}
                  onVolume={(db) => void run(...linkedVolumeCommands(project, t.id, db))}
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
                  meterMode={meterMode}
                  onMute={(mode) => void run(...linkedMuteCommands(project, t.id, mode))}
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
              {(view.vcas ? (project.vcas ?? []) : []).map((v, i) => (
                <VcaStrip
                  key={v.id}
                  vca={v}
                  project={project}
                  faderHeight={faderHeight}
                  underFader={underFader}
                  first={i === 0}
                  spilled={spilled === v.id}
                  onSpill={() => setSpill(spilled === v.id ? null : v.id)}
                />
              ))}
            </div>
            <MasterSection />
            <div className="mx-master-box" ref={masterBox} onScroll={() => scrollAlong(masterBox, tracksBox)}>
              <Strip
                track={null}
                alignConsole
                alignSends={anySendTarget}
                name="Master"
                color="var(--accent)"
                bus={project.master}
                automationMode={project.master_automation_mode}
                selected={false}
                narrow={false}
                faderHeight={faderHeight}
                peakReset={peakReset}
                meterMode={meterMode}
              />
            </div>
          </>
        )}
      </div>
    </div>
  );
}
