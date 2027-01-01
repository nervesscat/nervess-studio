import { useRef, useState, type PointerEvent as RPointerEvent } from "react";
import type { Track } from "../../api/types";
import { api, meters } from "../../api/client";
import { Knob, Meter, PanKnob, Toggle, memoLatest } from "../../components";
import { useStudio } from "../../store";
import { colorByType } from "./colors";
import { openContextMenu } from "../../overlays/ContextMenu";
import { trackMenu } from "./menus";
import { clickMode, muteCommands, slotName, soloCommands } from "../Mixer/helpers";
import { askConfirm, askText } from "../../overlays/questions";

/** A meter frame older than this reads as silence. */
const STALE_MS = 300;
const trackLevel = (id: number) =>
  meters.latest && performance.now() - meters.at < STALE_MS ? (meters.latest.tracks[String(id)] ?? null) : null;

interface Props {
  track: Track;
  index: number;
  height: number;
  selected: boolean;
  /** Track is silent because another one is soloed. */
  implicitMute: boolean;
  onGrab: (e: RPointerEvent<HTMLDivElement>) => void;
  dropTarget: boolean;
  /** How many groups the track sits in (indents the row). */
  depth?: number;
  /** Groups: tracks directly inside, whether folded shut, and the fold toggle. */
  childCount?: number;
  collapsed?: boolean;
  onToggleCollapsed?: () => void;
  /** Automation: lanes shown under the track, how many it has, and the show toggle. */
  automationOpen?: boolean;
  laneCount?: number;
  onToggleAutomation?: () => void;
}

/** Indent per group level, px. */
const INDENT = 12;

/** One row of the playlist's track list: colour, name, instrument, mute/solo/arm, volume. */
/** Re-renders only when its data changes (memoLatest): an edit elsewhere skips the row. */
export const TrackHeader = memoLatest(TrackHeaderView, "TrackHeader");

function TrackHeaderView({
  track,
  index,
  height,
  selected,
  implicitMute,
  onGrab,
  dropTarget,
  depth = 0,
  childCount = 0,
  collapsed = false,
  onToggleCollapsed,
  automationOpen = false,
  laneCount = 0,
  onToggleAutomation,
}: Props) {
  const isGroup = track.kind === "group";
  const run = useStudio((s) => s.run);
  const devices = useStudio((s) => s.devices);
  const freezeTrack = useStudio((s) => s.freezeTrack);
  // Freezing renders the whole track first: show it is working until the studio answers.
  const [freezing, setFreezing] = useState(false);
  const freeze = (on: boolean) => {
    setFreezing(true);
    void freezeTrack(track.id, on).finally(() => setFreezing(false));
  };
  const select = useStudio((s) => s.select);
  const [editing, setEditing] = useState<string | null>(null);
  const compact = height < 44;
  // The colour picker reports every move; send one command once it settles.
  const colorTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const pickColor = (color: string) => {
    clearTimeout(colorTimer.current);
    colorTimer.current = setTimeout(() => {
      if (color !== track.color) void run({ type: "set_track_color", track: track.id, color });
    }, 350);
  };

  const openDevice = (device: number) => {
    select({ selectedTrack: track.id, selectedDevice: device });
    useStudio.getState().setUi({ bottomOpen: true, bottomTab: "rack" });
  };
  const onMenu = async (e: React.MouseEvent) => {
    if ((e.target as HTMLElement).closest("input")) return;
    e.preventDefault();
    const { clientX, clientY } = e;
    const count = useStudio.getState().project?.tracks.length ?? index + 1;
    const presets = await api.trackPresets.list().then((l) => l.map((p) => p.name)).catch((): string[] => []);
    const fail = (err: unknown) => useStudio.getState().setError(err instanceof Error ? err.message : String(err));
    openContextMenu(
      clientX,
      clientY,
      trackMenu(track, index, count, {
        run: (...c) => void run(...c),
        rename: () => setEditing(track.name),
        openDevice,
        confirm: (message, action) => askConfirm(message, action, { danger: true }),
        freeze,
        noteSolo: () => useStudio.getState().note("solo_listen", { track: track.id }),
        colorAll: () => {
          const cmds = colorByType(useStudio.getState().project?.tracks ?? []);
          if (cmds.length) void run(...cmds);
        },
        savePreset: async (keepClips) => {
          const name = (await askText(keepClips ? "Track template name" : "Track preset name", track.name, "Save"))?.trim();
          if (name) void api.trackPresets.save({ track: track.id, name, keep_clips: keepClips }).catch(fail);
        },
        presets,
        addPreset: (name) => void api.trackPresets.add(name, index + 1).catch(fail),
      }),
    );
  };

  const rename = () => {
    const name = editing?.trim();
    setEditing(null);
    if (name && name !== track.name) void run({ type: "rename_track", track: track.id, name });
  };

  return (
    <div
      className={`pl-track${selected ? " is-selected" : ""}${implicitMute ? " is-implicit-mute" : ""}${dropTarget ? " is-drop" : ""}${isGroup ? " is-group" : ""}${track.frozen ? " is-frozen" : ""}`}
      style={{ height, paddingLeft: depth * INDENT }}
      data-depth={depth}
      data-testid="track-header"
      data-track-id={track.id}
      data-hint="Click: select · Drag: reorder · Double-click the name: rename · Right-click: track menu (colour, move, delete…)"
      data-frozen={track.frozen ? "true" : undefined}
      onContextMenu={(e) => void onMenu(e)}
      onPointerDown={(e) => {
        select({ selectedTrack: track.id });
        const t = e.target as HTMLElement;
        if (e.button === 0 && !t.closest("button, input, label, [role=slider], canvas")) onGrab(e);
      }}
    >
      <label className="pl-swatch" style={{ background: track.color }} title="Track colour">
        <input
          type="color"
          key={track.color}
          defaultValue={/^#[0-9a-f]{6}$/i.test(track.color) ? track.color : "#888888"}
          onChange={(e) => pickColor(e.target.value)}
        />
      </label>
      <div className="pl-track-main">
        <div className="pl-track-line">
          {isGroup ? (
            <button
              className="pl-fold"
              title={collapsed ? "Unfold the group (Alt+G)" : "Fold the group (Alt+G)"}
              aria-label={collapsed ? `Unfold ${track.name}` : `Fold ${track.name}`}
              aria-expanded={!collapsed}
              onClick={onToggleCollapsed}
            >
              {collapsed ? "▸" : "▾"}
            </button>
          ) : (
            <span className="pl-track-num">{index + 1}</span>
          )}
          {(track.frozen || freezing) && (
            <button
              className={`pl-frozen${freezing ? " is-busy" : ""}`}
              data-testid="frozen-badge"
              disabled={freezing}
              title={freezing ? "Rendering the track…" : `Frozen: plays ${track.frozen} instead of its devices. Click to unfreeze`}
              aria-label={freezing ? `Freezing ${track.name}` : `Unfreeze ${track.name}`}
              onClick={() => freeze(false)}
            >
              ❄
            </button>
          )}
          {editing !== null ? (
            <input
              className="pl-track-name-input"
              autoFocus
              value={editing}
              onChange={(e) => setEditing(e.target.value)}
              onBlur={rename}
              onKeyDown={(e) => {
                if (e.key === "Enter") rename();
                if (e.key === "Escape") setEditing(null);
                e.stopPropagation();
              }}
            />
          ) : (
            <span className="pl-track-name" title={`${track.name}\nDouble-click to rename`} onDoubleClick={() => setEditing(track.name)}>
              {track.name}
            </span>
          )}
        </div>
        {!compact && (
          <div className="pl-track-line">
            <span
              className={`pl-track-dev${track.instrument ? " has-device" : ""}`}
              title={track.instrument ? `${track.instrument.kind}: click to open in the device rack` : ""}
              onClick={() => track.instrument && openDevice(track.instrument.id)}
            >
              {isGroup
                ? `Group · ${childCount} ${childCount === 1 ? "track" : "tracks"}${collapsed ? " (folded)" : ""}`
                : track.kind === "audio"
                  ? "Audio"
                  : track.kind === "return"
                    ? "Return"
                    : track.instrument
                      ? slotName(track.instrument, devices)
                      : "No instrument"}
            </span>
          </div>
        )}
      </div>
      <div className="pl-track-ctl">
        {onToggleAutomation && (
          <button
            className={`pl-auto-toggle${automationOpen ? " on" : ""}${laneCount ? " has-lanes" : ""}`}
            title={`${automationOpen ? "Hide" : "Show"} automation (A)${laneCount ? `: ${laneCount} ${laneCount === 1 ? "lane" : "lanes"}` : ""}`}
            aria-label={`Automation of ${track.name}`}
            aria-pressed={automationOpen}
            onClick={onToggleAutomation}
          >
            A{laneCount > 0 && <sup>{laneCount}</sup>}
          </button>
        )}
        <Toggle
          on={track.mute}
          label="M"
          color="var(--mute)"
          title="Mute (Ctrl/Cmd-click: mute all others, Alt-click: all tracks)"
          onChange={(_, e) => {
            const p = useStudio.getState().project;
            if (p) void run(...muteCommands(p, track.id, clickMode(e)));
          }}
        />
        <Toggle
          on={track.solo}
          label="S"
          color="var(--solo)"
          title="Solo (Ctrl/Cmd-click: solo only this, Alt-click: all tracks)"
          onChange={(solo, e) => {
            const p = useStudio.getState().project;
            if (p) void run(...soloCommands(p, track.id, clickMode(e)));
            if (solo) useStudio.getState().note("solo_listen", { track: track.id });
          }}
        />
        {!isGroup && track.kind !== "return" && (
          <Toggle
            on={track.armed}
            label="●"
            color="var(--arm)"
            title="Record arm"
            onChange={(armed) => void run({ type: "set_track_armed", track: track.id, armed })}
          />
        )}
      </div>
      <Knob
        value={track.bus.volume_db}
        min={-60}
        max={6}
        default={0}
        unit="db"
        size={compact ? 18 : 24}
        ariaLabel={`${track.name} volume`}
        title={`Volume ${track.bus.volume_db.toFixed(1)} dB`}
        bipolar={false}
        onCommit={(volume_db) => void run({ type: "set_track_volume", track: track.id, volume_db })}
      />
      {!compact && (
        <PanKnob
          value={track.bus.pan}
          ariaLabel={`${track.name} pan`}
          size={20}
          onCommit={(pan) => void run({ type: "set_track_pan", track: track.id, pan })}
        />
      )}
      <Meter getLevel={() => trackLevel(track.id)} height={Math.max(12, height - 10)} width={6} title="Level" />
    </div>
  );
}
