import { useRef, useState } from "react";
import { meters } from "../../api/client";
import type { Command } from "../../api/types";
import { Knob, Meter, NumberDrag, Select } from "../../components";
import { SNAP_OPTIONS, type SnapId } from "../../lib/time";
import { meterCommand, tempoAt, tempoCommand, useTempoHere } from "../../lib/tempoHere";
import { formatCombo, GLOBAL, useShortcuts } from "../../shortcuts";
import { bindKeys, TRANSPORT_KEYS } from "../../shortcuts/keymap";
import { currentBeat, useStudio } from "../../store";
import { CpuMeter } from "./Cpu";
import { ExportDialog } from "../Export";
import { FileDialog } from "./FileDialog";
import { SaveTemplateDialog } from "./SaveTemplateDialog";
import { AudioSettingsDialog } from "./AudioSettings";
import { RecoverDialog } from "./RecoverDialog";
import { ImportInput } from "./ImportInput";
import { VersionsDialog } from "./VersionsDialog";
import { StartPage } from "../StartPage";
import { ProjectInfoDialog } from "./ProjectInfoDialog";
import { MetronomeControls } from "./MetronomeControls";
import { PianoKeys } from "./PianoKeys";
import { MediaDialog } from "./MediaDialog";
import { Position } from "./Position";
import { CaptureButton, RecordButton, RecordOptions } from "./RecordControls";
import { DENOMINATORS, parseTempo, pushTap, tapBpm } from "./tap";
import "./transport.css";
import { tip, useShortcutTips } from "../../shortcuts/tip";
import { undoText } from "../../lib/undoLabel";
import { Icon } from "../../components/Icon";


const SNAPS = SNAP_OPTIONS.map((o) => ({ value: o.id, label: o.label }));
const DENS = DENOMINATORS.map((d) => ({ value: d, label: String(d) }));

/** A meter frame older than this reads as silence (the engine stopped sending). */
const STALE_MS = 300;
const masterLevel = () =>
  meters.latest && performance.now() - meters.at < STALE_MS ? meters.latest.master : ([0, 0] as const);

const st = useStudio.getState;
const run = (cmd: Command) => void st().run(cmd);

/** The bar across the top: file, project, undo, transport, position, tempo, metre, snap, master. */
export function TransportBar() {
  useShortcutTips();
  const project = useStudio((s) => s.project);
  const playing = useStudio((s) => s.transport.playing);
  const snap = useStudio((s) => s.ui.snap);
  const connected = useStudio((s) => s.connected);
  const [taps, setTaps] = useState<number[]>([]);
  const [renaming, setRenaming] = useState<string | null>(null);
  const tapTimer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const sig = project?.time_signature ?? [4, 4];
  const bpm = project?.tempo_bpm ?? 120;
  const here = useTempoHere();
  const loop = project?.loop_region ?? null;

  const tap = () => {
    const next = pushTap(taps, performance.now());
    setTaps(next);
    const t = tapBpm(next);
    // Commit once the tapping settles: one command, not one per tap.
    clearTimeout(tapTimer.current);
    if (t !== null) tapTimer.current = setTimeout(() => {
      const p = st().project;
      if (p) void run(tempoCommand(t, tempoAt(p, currentBeat()).bpmFrom));
    }, 600);
  };
  const tapped = tapBpm(taps);
  // Tap tempo lives with its taps; global, so it works wherever focus is (a panel's T wins).
  useShortcuts(GLOBAL, bindKeys(TRANSPORT_KEYS, { "Tap tempo": () => project && tap() }));

  const rename = () => {
    const name = renaming?.trim();
    setRenaming(null);
    if (name && project && name !== project.name) run({ type: "set_project_name", name });
  };

  return (
    <div className="tp">
      <div className="tp-group">
        <span className="tp-logo" title="nervess studio">
          N
        </span>
        <ImportInput />
        {renaming !== null ? (
          <input
            className="tp-name-input"
            autoFocus
            value={renaming}
            onChange={(e) => setRenaming(e.target.value)}
            onFocus={(e) => e.target.select()}
            onBlur={rename}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === "Enter") rename();
              if (e.key === "Escape") setRenaming(null);
            }}
          />
        ) : (
          <span
            className="tp-name"
            title={`${project?.file?.path ?? "Not saved yet"}. Double-click to rename.`}
            onDoubleClick={() => project && setRenaming(project.name)}
          >
            {project?.name ?? "—"}
          </span>
        )}
        {/* Its room is always kept, and it stands outside the name, which may be cut. */}
        <span className="tp-dirty" title={project?.file?.dirty ? "Unsaved changes" : undefined}>
          {project?.file?.dirty ? "●" : ""}
        </span>
      </div>

      <div className="tp-group">
        <button
          className="tp-btn"
          aria-label="Undo"
          title={tip(undoText("Undo", project?.undo_label), "Undo")}
          disabled={!project?.can_undo}
          onClick={() => void st().undo()}
        >
          <Icon name="undo" />
        </button>
        <button
          className="tp-btn"
          aria-label="Redo"
          title={tip(undoText("Redo", project?.redo_label), "Redo")}
          disabled={!project?.can_redo}
          onClick={() => void st().redo()}
        >
          <Icon name="redo" />
        </button>
      </div>

      <div className="tp-group">
        <button className="tp-btn" title={`${tip("Go to start", "Go to start")}; ${tip("song end", "Go to the song end")}`} aria-label="Go to start" onClick={() => void st().seek(0)}>
          <Icon name="toStart" />
        </button>
        <button
          className={`tp-btn tp-play${playing ? " on" : ""}`}
          title={tip("Play / stop", "Play / stop")}
          disabled={!connected}
          onClick={() => void st().togglePlay()}
        >
          <Icon name={playing ? "pause" : "play"} />
        </button>
        <button className="tp-btn" title="Stop; again: back to start" disabled={!connected} aria-label="Stop" onClick={() => void st().stop()}>
          <Icon name="stop" size={12} />
        </button>
        <RecordButton />
        <CaptureButton />
        <button
          className={`tp-btn${loop ? " on" : ""}`}
          title={`${tip("Loop", "Loop on / off")}${loop ? `: beats ${loop[0]}–${loop[1]}` : ""}`}
          disabled={!project}
          onClick={() => void st().toggleLoop()}
          aria-label="Loop"
        >
          <Icon name="loop" />
        </button>
      </div>

      <Position sig={sig} bpm={bpm} />

      <div className="tp-group" data-testid="record-options">
        <MetronomeControls />
        <RecordOptions />
        <PianoKeys />
      </div>

      <div className="tp-group">
        <div className="tp-field" title={`Tempo${here.bpmFrom > 0 ? " from the last change before the playhead" : ""}: drag, wheel or double-click to type; ${formatCombo("Ctrl+ArrowUp")} / ${formatCombo("Ctrl+ArrowDown")} ±1, with Shift ±0.1`}>
          <NumberDrag
            value={here.bpm}
            min={20}
            max={999}
            step={0.1}
            pixelsPerStep={0.5}
            width={58}
            parse={(t) => parseTempo(t) ?? NaN}
            format={(v) => (Number.isInteger(v) ? String(v) : v.toFixed(1))}
            disabled={!project}
            onCommit={(v) => run(tempoCommand(v, here.bpmFrom))}
          />
          <span className="tp-unit">BPM</span>
        </div>
        <button className="tp-btn tp-tap" title={tip("Tap tempo", "Tap tempo")} disabled={!project} onClick={tap}>
          {tapped !== null ? tapped.toFixed(0) : "TAP"}
        </button>
        <div className="tp-field" title={`Time signature${here.sigFrom > 0 ? " from the last change before the playhead" : ""}`}>
          <NumberDrag
            value={here.sig[0]}
            min={1}
            max={32}
            step={1}
            width={26}
            disabled={!project}
            onCommit={(numerator) => run(meterCommand([numerator, here.sig[1]], here.sigFrom))}
          />
          <span className="tp-unit">/</span>
          <Select
            value={here.sig[1]}
            options={DENS}
            width={40}
            disabled={!project}
            onChange={(denominator) => run(meterCommand([here.sig[0], denominator], here.sigFrom))}
          />
        </div>
      </div>

      <div className="tp-group tp-snap">
        <div className="tp-field" title="Snap grid (Alt while dragging bypasses it)">
          <span className="tp-unit">SNAP</span>
          <Select<SnapId> value={snap} options={SNAPS} width={96} onChange={(s) => st().setUi({ snap: s })} />
        </div>
      </div>

      <span className="tp-fill" />

      <div className="tp-group">
        <CpuMeter />
      </div>

      <div className="tp-group tp-master">
        <span className="tp-unit">MASTER</span>
        <Knob
          value={project?.master.volume_db ?? 0}
          min={-60}
          max={6}
          default={0}
          unit="db"
          size={26}
          bipolar={false}
          disabled={!project}
          title="Master volume"
          ariaLabel="Master volume"
          onCommit={(volume_db) => run({ type: "set_master_volume", volume_db })}
        />
        <Meter getLevel={masterLevel} height={34} width={16} title="Master level" />
      </div>
      <button className="icon-btn tp-help" title={tip("Keyboard shortcuts", "Keyboard map")} aria-label="Keyboard shortcuts" onClick={() => st().setUi({ helpOpen: true })}>
        <Icon name="help" />
      </button>
      <FileDialog />
      <SaveTemplateDialog />
      <RecoverDialog />
      <VersionsDialog />
      <StartPage />
      <ProjectInfoDialog />
      <MediaDialog />
      <AudioSettingsDialog />
      <ExportDialog />
    </div>
  );
}
