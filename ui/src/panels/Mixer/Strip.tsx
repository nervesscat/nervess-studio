import { useRef, useState } from "react";
import { meters } from "../../api/client";
import type { AutomationMode, AutomationTarget, Bus, Device, DeviceInfo, Id, Project, Send, Track } from "../../api/types";
import { CpuShare, Fader, Learnable, PanKnob, Toggle, memoLatest } from "../../components";
import { Dsp } from "./Dsp";
import { useStudio } from "../../store";
import { clickMode, insertDropCommands, levelFrom, slotName, type ClickMode } from "./helpers";
import { modeTicks, rmsFrom, scaleTitle, type MeterMode } from "./meterModes";
import { ModeMeter } from "./ModeMeter";
import { recordMove, releaseMove } from "../../automation/passes";
import { AutoMode } from "./AutoMode";
import { Clip } from "./Clip";
import { InsertAb } from "./InsertAb";
import { ConsoleRow } from "./ConsoleRow";
import { Icon, ICON_NAMES, ICONS, trackIcon } from "./icons";
import { linkLetter } from "./console";
import { Monitor } from "./Monitor";
import { Peak } from "./Peak";
import { Sends } from "./Sends";
import { Mono } from "./Mono";
import { Words } from "./Words";
import { insertMenu } from "./insertMenu";
import { openContextMenu } from "../../overlays/ContextMenu";
import { isMissing, missingEffect, missingWord } from "../../lib/missingDevices";
import { openTrackMenu } from "../Playlist/openTrackMenu";

export interface StripProps {
  /** Track id, or null for master. */
  track: Id | null;
  name: string;
  color: string;
  bus: Bus;
  instrument?: Device | null;
  mute?: boolean;
  solo?: boolean;
  armed?: boolean;
  /** A return bus: no instrument, no arm, no sends of its own. */
  isReturn?: boolean;
  /** No sends of its own but others have them: keep the fader level with theirs. */
  alignSends?: boolean;
  /** Master: leave room level with the tracks' console rows. */
  alignConsole?: boolean;
  /** The first return strip (a divider before it). */
  firstReturn?: boolean;
  /** This track's sends and the returns it can send to (none for master and returns). */
  sends?: readonly Send[];
  returns?: readonly { id: Id; name: string }[];
  /** Groups: whether the tracks inside are folded away, how many sit directly in it, and the toggle. */
  folded?: boolean;
  foldCount?: number;
  onFold?: () => void;
  /** Dimmed: muted, or silenced by another track's solo. */
  silent?: boolean;
  /** The channel's automation mode (read when unset). */
  automationMode?: AutomationMode;
  selected: boolean;
  narrow: boolean;
  faderHeight: number;
  peakReset: number;
  /** How the meter reads (peak, RMS, K-scale…): the mixer header picks it for every strip. */
  meterMode?: MeterMode;
  onMute?: (mode: ClickMode) => void;
  onSolo?: (mode: ClickMode) => void;
  /** The track, for its input monitor switch (shown on armed audio tracks). */
  monitorTrack?: Track;
  /** Where the track goes (absent for master): the group it feeds, or null for master, and the
   * groups it may feed. A return always goes to the master and shows it disabled. */
  output?: { group: Id | null; targets: readonly { id: Id; name: string }[] };
  onOutput?: (group: Id | null) => void;
  /** Strip drag-and-drop: `after` = dropped on the right half. */
  onDropStrip?: (dragged: Id, after: boolean) => void;
  /** The track itself and the project, for the console row (trim, polarity, width, link, VCA). */
  model?: { track: Track; project: Project };
  /** Solo safe: shown on the solo button; Shift-click toggles it. */
  soloSafe?: boolean;
  onSoloSafe?: (safe: boolean) => void;
  /** A fader move; defaults to setting this strip's own volume (links move a group). */
  onVolume?: (db: number) => void;
}

const STRIP_TYPE = "application/x-nervess-strip";
const INSERT_TYPE = "application/x-nervess-insert";

/** One channel strip: name, inserts, pan, mute/solo/arm, peak, fader and meter. */
/** Re-renders only when its data changes (memoLatest): an edit on another track skips it. */
export const Strip = memoLatest(StripView, "Strip");

function StripView(p: StripProps) {
  const run = useStudio((s) => s.run);
  const select = useStudio((s) => s.select);
  const setUi = useStudio((s) => s.setUi);
  const devices = useStudio((s) => s.devices);
  const selectedDevice = useStudio((s) => s.selectedDevice);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [drop, setDrop] = useState<"before" | "after" | null>(null);
  const colorTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const isMaster = p.track === null;
  const volumeTarget: AutomationTarget = p.track === null ? { type: "master_volume" } : { type: "track_volume", track: p.track };
  const key = p.track ?? "master";
  const mode = p.meterMode ?? "peak";

  const pick = (device?: Id) =>
    select(isMaster ? { selectedDevice: device ?? null } : { selectedTrack: p.track, ...(device !== undefined ? { selectedDevice: device } : {}) });
  /** Opens a device in the rack. */
  const missingNote = (d: Device, instrument: boolean) => (isMissing(d, devices) ? `, ${missingWord(d.kind).toLowerCase()}. ${missingEffect(instrument)}` : "");
  const openDevice = (device: Id) => {
    pick(device);
    setUi({ bottomOpen: true, bottomTab: "rack" });
  };

  const pickColor = (color: string) => {
    clearTimeout(colorTimer.current);
    colorTimer.current = setTimeout(() => {
      if (p.track !== null && color !== p.color) void run({ type: "set_track_color", track: p.track, color });
    }, 250);
  };

  /** An insert dropped into this strip's chain at `index`: moved here, or copied with Alt. */
  const dropInsert = (dragged: Id, index: number, copy: boolean) => {
    const project = useStudio.getState().project;
    if (!project) return;
    const cmds = insertDropCommands(project, dragged, p.track, index, copy);
    if (cmds.length > 0) void run(...cmds);
  };
  const overInsert = (e: React.DragEvent) => {
    if (!e.dataTransfer.types.includes(INSERT_TYPE)) return false;
    e.preventDefault();
    e.stopPropagation();
    e.dataTransfer.dropEffect = e.altKey ? "copy" : "move";
    return true;
  };

  return (
    <div
      className={`mx-strip${p.selected ? " is-selected" : ""}${p.silent ? " is-silent" : ""}${isMaster ? " is-master" : ""}${p.isReturn ? " is-return" : ""}${p.firstReturn ? " is-first-return" : ""}${p.narrow ? " is-narrow" : ""}${drop ? ` drop-${drop}` : ""}`}
      data-testid="mixer-strip"
      data-track-id={key}
      onPointerDown={() => !isMaster && !p.selected && pick()}
      onContextMenu={(e) => {
        // An insert has its own menu.
        if (!e.defaultPrevented && p.model) void openTrackMenu(e, p.model.track, { rename: () => setRenaming(p.name), across: true });
      }}
      onDragOver={(e) => {
        if (isMaster || !e.dataTransfer.types.includes(STRIP_TYPE)) return;
        e.preventDefault();
        const r = e.currentTarget.getBoundingClientRect();
        setDrop(e.clientX > r.left + r.width / 2 ? "after" : "before");
      }}
      onDragLeave={() => setDrop(null)}
      onDrop={(e) => {
        const side = drop;
        setDrop(null);
        const dragged = Number(e.dataTransfer.getData(STRIP_TYPE));
        if (!side || !dragged) return;
        e.preventDefault();
        p.onDropStrip?.(dragged, side === "after");
      }}
    >
      {isMaster ? (
        <div className="mx-color" style={{ background: p.color }} />
      ) : (
        <label className="mx-color is-pick" style={{ background: p.color }} title="Track colour">
          <input type="color" key={p.color} defaultValue={/^#[0-9a-f]{6}$/i.test(p.color) ? p.color : "#4ea1d3"} onChange={(e) => pickColor(e.target.value)} />
        </label>
      )}
      {renaming !== null ? (
        <input
          className="mx-rename"
          autoFocus
          value={renaming}
          onChange={(e) => setRenaming(e.target.value)}
          onFocus={(e) => e.target.select()}
          onBlur={() => {
            if (renaming.trim() && renaming !== p.name && p.track !== null) void run({ type: "rename_track", track: p.track, name: renaming.trim() });
            setRenaming(null);
          }}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") (e.target as HTMLInputElement).blur();
            if (e.key === "Escape") setRenaming(null);
          }}
        />
      ) : (
        <div
          className="mx-name"
          draggable={!isMaster}
          onDragStart={(e) => {
            if (p.track === null) return;
            e.dataTransfer.setData(STRIP_TYPE, String(p.track));
            e.dataTransfer.effectAllowed = "move";
          }}
          title={isMaster ? "Master" : `${p.name}: drag to reorder, double-click to rename`}
          onDoubleClick={() => !isMaster && setRenaming(p.name)}
        >
          {p.folded !== undefined && (
            <button
              className="mx-fold"
              title={p.folded ? `Show the ${p.foldCount ?? 0} tracks inside` : "Fold the tracks inside away"}
              aria-label={p.folded ? `Unfold ${p.name}` : `Fold ${p.name}`}
              aria-expanded={!p.folded}
              onClick={(e) => {
                e.stopPropagation();
                p.onFold?.();
              }}
            >
              {p.folded ? `▸${p.foldCount ?? 0}` : "▾"}
            </button>
          )}
          {p.model && <IconPick track={p.model.track} />}
          {p.name}
          {p.model?.track.link != null && <span className="mx-link-badge" title={`Link group ${linkLetter(p.model.track.link)}`}>{linkLetter(p.model.track.link)}</span>}
        </div>
      )}

      {p.model && <ConsoleRow track={p.model.track} project={p.model.project} narrow={p.narrow} />}
      {isMaster && p.alignConsole && <div className="mx-console-spacer" />}

      <div
        className="mx-inserts"
        onDragOver={overInsert}
        onDrop={(e) => {
          const dragged = Number(e.dataTransfer.getData(INSERT_TYPE));
          if (!dragged) return;
          e.preventDefault();
          e.stopPropagation();
          dropInsert(dragged, p.bus.effects.length, e.altKey);
        }}
      >
        {p.instrument && (
          <div
            className={`mx-insert is-instrument${selectedDevice === p.instrument.id ? " is-selected" : ""}${isMissing(p.instrument, devices) ? " is-missing" : ""}`}
            title={`Instrument: ${slotName(p.instrument, devices)}${missingNote(p.instrument, true)} (click to open in the rack)`}
            onClick={() => openDevice(p.instrument!.id)}
          >
            <span className="mx-insert-name">{isMissing(p.instrument, devices) ? "⚠ " : ""}{slotName(p.instrument, devices)}</span>
          </div>
        )}
        {p.bus.effects.map((d, i) => (
          <div
            key={d.id}
            draggable
            className={`mx-insert${d.bypass ? " is-bypassed" : ""}${selectedDevice === d.id ? " is-selected" : ""}${isMissing(d, devices) ? " is-missing" : ""}`}
            data-hint="Click: open in the rack · Drag: reorder, or onto another strip (Alt-drag copies) · Dot: bypass"
            title={`${slotName(d, devices)}${d.bypass ? " (bypassed)" : ""}${missingNote(d, false)}: click to open, drag to reorder or onto another strip (Alt-drag copies), right-click for more`}
            onClick={() => openDevice(d.id)}
            onContextMenu={(e) => {
              e.preventDefault();
              const info = devices.find((x) => x.kind === d.kind);
              const items = insertMenu(d, info, i, p.bus.effects.length, (...c) => void run(...c), () => openDevice(d.id));
              openContextMenu(e.clientX, e.clientY, items);
            }}
            onDragStart={(e) => {
              e.stopPropagation();
              e.dataTransfer.setData(INSERT_TYPE, String(d.id));
              e.dataTransfer.effectAllowed = "copyMove";
            }}
            onDragOver={overInsert}
            onDrop={(e) => {
              const dragged = Number(e.dataTransfer.getData(INSERT_TYPE));
              if (!dragged) return;
              e.preventDefault();
              e.stopPropagation();
              const r = e.currentTarget.getBoundingClientRect();
              dropInsert(dragged, e.clientY > r.top + r.height / 2 ? i + 1 : i, e.altKey);
            }}
          >
            <span
              className="mx-dot"
              title={d.bypass ? "Enable" : "Bypass"}
              onClick={(e) => {
                e.stopPropagation();
                void run({ type: "set_bypass", device: d.id, bypass: !d.bypass });
              }}
            />
            <span className="mx-insert-name">{isMissing(d, devices) ? "⚠ " : ""}{slotName(d, devices)}</span>
            <InsertAb device={d} info={devices.find((i) => i.kind === d.kind)} />
          </div>
        ))}
        <div className="mx-insert-tools">
          <AddInsert devices={devices} onPick={(kind) => void run({ type: "add_effect", track: p.track, kind, name: null, index: null })} />
          <Words track={p.track} name={p.name} />
        </div>
      </div>

      <div className="mx-pan">
        {isMaster ? (
          <div className="mx-pan-spacer" />
        ) : (
          <Learnable target={{ type: "track_pan", track: p.track! }}>
            <PanKnob value={p.bus.pan} ariaLabel={`${p.name} pan`} onCommit={(pan) => p.track !== null && void run({ type: "set_track_pan", track: p.track, pan })} />
          </Learnable>
        )}
      </div>

      <Mono track={p.track} name={p.name} on={!!p.bus.mono} />

      {p.track !== null && p.returns && p.returns.length > 0 ? (
        <Sends track={p.track} trackName={p.name} sends={p.sends ?? []} returns={p.returns} />
      ) : (
        p.alignSends && <div className="mx-sends-spacer" />
      )}

      <AutoMode track={p.track} name={p.name} mode={p.automationMode ?? "read"} />
      <div className="mx-buttons">
        {p.track !== null && (
          <>
            <Learnable target={{ type: "track_mute", track: p.track }} altClick={false}>
              <Toggle on={!!p.mute} sweep={{ kind: "mute", track: p.track }} label="M" color="var(--mute)" title="Mute (Drag over others: mute them too, Ctrl/Cmd-click: mute all others, Alt-click: all tracks)" onChange={(_, e) => p.onMute?.(clickMode(e))} />
            </Learnable>
            <Learnable target={{ type: "track_solo", track: p.track }} altClick={false}>
              <span className={`solo-btn${p.soloSafe ? " is-safe" : ""}`}>
                <Toggle
                  on={!!p.solo}
                  sweep={{ kind: "solo", track: p.track }}
                  label="S"
                  color="var(--solo)"
                  title={`Solo (Drag over others: solo them too, Ctrl/Cmd-click: solo only this, Alt-click: all tracks, Shift-click: solo safe${p.soloSafe ? ", now on" : ""})`}
                  onChange={(_, e) => (e.shiftKey ? p.onSoloSafe?.(!p.soloSafe) : p.onSolo?.(clickMode(e)))}
                />
              </span>
            </Learnable>
            {!p.isReturn && (
              <Learnable target={{ type: "track_armed", track: p.track }} altClick={false}>
                <Toggle
                  on={!!p.armed}
                  sweep={{ kind: "armed", track: p.track }}
                  label="●"
                  color="var(--arm)"
                  title="Record arm (Drag over others: arm them too)"
                  onChange={(armed) => p.track !== null && void run({ type: "set_track_armed", track: p.track, armed })}
                />
              </Learnable>
            )}
            {p.monitorTrack && <Monitor track={p.monitorTrack} />}
          </>
        )}
      </div>

      <div className="mx-readouts">
        <Peak meterKey={key} resetToken={p.peakReset} />
        {isMaster && <Clip resetToken={p.peakReset} />}
        {p.track !== null && <Dsp track={p.track} />}
        <CpuShare scope={{ track: key }} className="mx-cpu" />
      </div>
      <div className="mx-fader">
        <Learnable target={p.track === null ? { type: "master_volume" } : { type: "track_volume", track: p.track }}>
          <Fader
            value={p.bus.volume_db}
            height={p.faderHeight}
            label={p.name}
            onChange={(db) => void recordMove(p.automationMode ?? "read", volumeTarget, db)}
            onCommit={(volume_db) => {
              // Touch, latch and write record the move into the volume lane while playing.
              if (releaseMove(volumeTarget, volume_db)) return;
              if (p.onVolume) p.onVolume(volume_db);
              else void run(isMaster ? { type: "set_master_volume", volume_db } : { type: "set_track_volume", track: p.track, volume_db });
            }}
          />
        </Learnable>
        <ModeMeter
          mode={mode}
          height={p.faderHeight}
          width={isMaster ? 14 : 10}
          resetToken={p.peakReset}
          getPeak={() => levelFrom(meters.latest, meters.at, performance.now(), key)}
          getRms={() => rmsFrom(meters.latest, meters.at, performance.now(), key)}
        />
        <MeterScale mode={mode} height={p.faderHeight} labels={!p.narrow} />
      </div>
      {p.output && (
        <select
          className="mx-output"
          aria-label={`${p.name} output`}
          title={p.isReturn ? "Output: returns always go to the master" : "Output: the master, or a group track"}
          value={p.output.group === null ? "" : String(p.output.group)}
          disabled={p.isReturn}
          onChange={(e) => p.onOutput?.(e.target.value === "" ? null : Number(e.target.value))}
          onKeyDown={(e) => e.stopPropagation()}
        >
          <option value="">Master</option>
          {p.output.targets.map((g) => (
            <option key={g.id} value={g.id}>
              {g.name}
            </option>
          ))}
        </select>
      )}
    </div>
  );
}

/** A strip's icon; its menu picks another, or Auto (guessed from the track). */
function IconPick({ track }: { track: Track }) {
  const run = useStudio((s) => s.run);
  const shown = trackIcon(track);
  return (
    <label className={`mx-icon${track.icon ? " is-set" : ""}`} title={`Icon: ${ICONS[shown].label}${track.icon ? "" : " (auto)"}`} onDoubleClick={(e) => e.stopPropagation()}>
      <Icon name={shown} />
      <select
        aria-label={`${track.name} icon`}
        value={track.icon ?? ""}
        onKeyDown={(e) => e.stopPropagation()}
        onChange={(e) => void run({ type: "set_track_icon", track: track.id, icon: e.target.value || null })}
      >
        <option value="">Auto</option>
        {ICON_NAMES.map((n) => (
          <option key={n} value={n}>
            {ICONS[n].label}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Marks beside the meter on the selected mode's own (linear-in-dB) scale: dB, or K units. */
function MeterScale({ mode, height, labels }: { mode: MeterMode; height: number; labels: boolean }) {
  return (
    <div className={`mx-scale${labels ? "" : " is-bare"}`} style={{ height }} data-testid="mixer-scale" data-mode={mode} title={scaleTitle(mode)} aria-hidden>
      {modeTicks(mode, height).map(({ value, zero, label, y }) => (
        <div key={value} className={`mx-scale-tick${zero ? " is-unity" : ""}`} style={{ top: y }}>
          {labels && <span>{label}</span>}
        </div>
      ))}
    </div>
  );
}

function AddInsert({ devices, onPick }: { devices: DeviceInfo[]; onPick: (kind: string) => void }) {
  const effects = devices.filter((d) => d.role === "effect").sort((a, b) => a.category.localeCompare(b.category) || a.name.localeCompare(b.name));
  if (!effects.length) return null;
  return (
    <select className="mx-add" value="" title="Add an effect" aria-label="Add an effect" onChange={(e) => e.target.value && onPick(e.target.value)} onKeyDown={(e) => e.stopPropagation()}>
      <option value="">+</option>
      {effects.map((d) => (
        <option key={d.kind} value={d.kind}>
          {d.category ? `${d.category} · ` : ""}
          {d.name}
        </option>
      ))}
    </select>
  );
}
