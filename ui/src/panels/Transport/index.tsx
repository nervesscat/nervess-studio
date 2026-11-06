import { useRef, useState } from "react";
import { meters } from "../../api/client";
import type { Command } from "../../api/types";
import { Knob, Meter, NumberDrag, Select } from "../../components";
import { SNAP_OPTIONS, type SnapId } from "../../lib/time";
import { formatCombo } from "../../shortcuts";
import { useStudio } from "../../store";
import { ExportDialog } from "./ExportDialog";
import { FileDialog } from "./FileDialog";
import { FileMenu } from "./FileMenu";
import { Position } from "./Position";
import { DENOMINATORS, parseTempo, pushTap, tapBpm } from "./tap";
import "./transport.css";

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
  const project = useStudio((s) => s.project);
  const playing = useStudio((s) => s.transport.playing);
  const recording = useStudio((s) => s.transport.recording);
  const snap = useStudio((s) => s.ui.snap);
  const metronome = useStudio((s) => s.ui.metronome);
  const connected = useStudio((s) => s.connected);
  const [taps, setTaps] = useState<number[]>([]);
  const [renaming, setRenaming] = useState<string | null>(null);
  const tapTimer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const sig = project?.time_signature ?? [4, 4];
  const bpm = project?.tempo_bpm ?? 120;
  const loop = project?.loop_region ?? null;

  const tap = () => {
    const next = pushTap(taps, performance.now());
    setTaps(next);
    const t = tapBpm(next);
    // Commit once the tapping settles: one command, not one per tap.
    clearTimeout(tapTimer.current);
    if (t !== null) tapTimer.current = setTimeout(() => run({ type: "set_tempo", bpm: t }), 600);
  };
  const tapped = tapBpm(taps);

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
        <FileMenu />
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
            {project?.file?.dirty && (
              <span className="tp-dirty" title="Unsaved changes">
                {" "}
                ●
              </span>
            )}
          </span>
        )}
      </div>

      <div className="tp-group">
        <button
          className="tp-btn"
          title={`Undo (${formatCombo("Ctrl+Z")})`}
          disabled={!project?.can_undo}
          onClick={() => void st().undo()}
        >
          ↶
        </button>
        <button
          className="tp-btn"
          title={`Redo (${formatCombo("Ctrl+Shift+Z")})`}
          disabled={!project?.can_redo}
          onClick={() => void st().redo()}
        >
          ↷
        </button>
      </div>

      <div className="tp-group">
        <button className="tp-btn" title="Go to start (Home)" onClick={() => void st().seek(0)}>
          ⏮
        </button>
        <button
          className={`tp-btn tp-play${playing ? " on" : ""}`}
          title="Play / pause (Space)"
          disabled={!connected}
          onClick={() => void st().togglePlay()}
        >
          {playing ? "❚❚" : "▶"}
        </button>
        <button className="tp-btn" title="Stop; again: back to start" disabled={!connected} onClick={() => void st().stop()}>
          ■
        </button>
        <button
          className={`tp-btn tp-rec${recording ? " on" : ""}`}
          title={`Record arm (${formatCombo("Ctrl+R")})`}
          onClick={() => st().toggleRecord()}
        >
          ●
        </button>
        <button
          className={`tp-btn${loop ? " on" : ""}`}
          title={`Loop (${formatCombo("Ctrl+L")})${loop ? `: beats ${loop[0]}–${loop[1]}` : ""}`}
          disabled={!project}
          onClick={() => void st().toggleLoop()}
        >
          ⟲
        </button>
      </div>

      <Position sig={sig} bpm={bpm} />

      <div className="tp-group">
        <div className="tp-field" title="Tempo: drag, wheel or double-click to type">
          <NumberDrag
            value={bpm}
            min={20}
            max={999}
            step={0.1}
            pixelsPerStep={0.5}
            width={58}
            parse={(t) => parseTempo(t) ?? NaN}
            format={(v) => (Number.isInteger(v) ? String(v) : v.toFixed(1))}
            disabled={!project}
            onCommit={(v) => run({ type: "set_tempo", bpm: v })}
          />
          <span className="tp-unit">BPM</span>
        </div>
        <button className="tp-btn tp-tap" title="Tap tempo" disabled={!project} onClick={tap}>
          {tapped !== null ? tapped.toFixed(0) : "TAP"}
        </button>
        <div className="tp-field" title="Time signature">
          <NumberDrag
            value={sig[0]}
            min={1}
            max={32}
            step={1}
            width={26}
            disabled={!project}
            onCommit={(numerator) => run({ type: "set_time_signature", numerator, denominator: sig[1] })}
          />
          <span className="tp-unit">/</span>
          <Select
            value={sig[1]}
            options={DENS}
            width={40}
            disabled={!project}
            onChange={(denominator) => run({ type: "set_time_signature", numerator: sig[0], denominator })}
          />
        </div>
      </div>

      <div className="tp-group">
        <div className="tp-field" title="Snap grid (Alt while dragging bypasses it)">
          <span className="tp-unit">SNAP</span>
          <Select<SnapId> value={snap} options={SNAPS} width={78} onChange={(s) => st().setUi({ snap: s })} />
        </div>
        <button className={`tp-btn${metronome ? " on" : ""}`} title="Metronome" onClick={() => st().setUi({ metronome: !metronome })}>
          ♩
        </button>
      </div>

      <span className="tp-fill" />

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
          onCommit={(volume_db) => run({ type: "set_master_volume", volume_db })}
        />
        <Meter getLevel={masterLevel} height={34} width={16} title="Master level" />
      </div>
      <button className="icon-btn tp-help" title="Keyboard shortcuts (F1)" onClick={() => st().setUi({ helpOpen: true })}>
        ?
      </button>
      <FileDialog />
      <ExportDialog />
    </div>
  );
}
