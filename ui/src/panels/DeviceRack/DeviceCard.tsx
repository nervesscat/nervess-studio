import { deviceMenu } from "./menus";
import { openContextMenu } from "../../overlays/ContextMenu";
import { useEffect, useRef, useState } from "react";
import type { Device, DeviceInfo, Id, ParamInfo } from "../../api/types";
import { CpuShare, DevicePicker, Learnable, LearnDevice, NumberDrag, Toggle, noteEvent, memoLatest } from "../../components";
import { api } from "../../api/client";
import { useStudio } from "../../store";
import { AutoParam } from "./AutoParam";
import { DeviceViewStrip } from "../../devices";
import { DeviceFace, faceFor } from "./faces";
import type { FaceKind } from "./faces/detect";
import { dataFields } from "./dataFields";
import { isSourceDrag } from "./faces/drop";
import { libraryDrop, loadLibraryDrop } from "./faces/soundfont";
import { isMissing, missingEffect, missingWord } from "../../lib/missingDevices";
import { rescanPlugins } from "../../lib/rescanPlugins";
import { errorText, toast } from "../../overlays/toasts";
import { useUsual } from "./usual";
import { useLines } from "./lines";
import { MacroStrip } from "./MacroStrip";
import { MidiOutPort } from "./MidiOutPort";
import { setAb, useAb } from "./abStore";
import { SidechainPicker } from "./SidechainPicker";
import { Sf2PresetField } from "./Sf2PresetField";
import { PluginCrashStrip, PluginSandboxSwitch } from "./PluginCrash";
import { Vst3PresetPicker } from "./Vst3Presets";
import { editorTrouble, abCopyAToB, abHeard, abSwitch, defaultsOf, filterGroups, groupParams, isHostedKind, isChanged, matchingPreset, paramValue, presetCommands, presetsOf, presetValues, randomValues, setParamsCommand, stepPreset, type Preset } from "./helpers";
import { askSavePreset } from "../Presets/SavePreset";
import { loadUserPresets, useUserPresets } from "../../lib/userPresets";
import { Icon } from "../../components/Icon";

export interface DeviceCardProps {
  device: Device;
  info: DeviceInfo | undefined;
  role: "instrument" | "effect";
  /** Position in the effect chain (effects only) and the chain's length. */
  index?: number;
  count?: number;
  selected: boolean;
  /** Effects: drag-and-drop reorder. */
  onDropDevice?: (dragged: Id, index: number) => void;
  /** Instruments: swap for another kind. */
  onSwap?: (kind: string) => void;
}

const DRAG_TYPE = "application/x-nervess-device";

/** Kinds shown as knob rows although they have a face (the human switched), kept per browser. */
const KNOBS_KEY = "nervess.rack.knobs";
function knobKinds(): Set<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(KNOBS_KEY) ?? "[]") as string[]);
  } catch {
    return new Set();
  }
}
function setKnobKind(kind: string, knobs: boolean) {
  const s = knobKinds();
  if (knobs) s.add(kind);
  else s.delete(kind);
  try {
    localStorage.setItem(KNOBS_KEY, JSON.stringify([...s]));
  } catch {
    // storage unavailable: the choice lasts until reload
  }
}

/** Copied device settings; paste works on a device of the same kind. */
let copied: { kind: string; params: Record<string, number> } | null = null;


/** One device in the rack: header (power, name, presets, tools, order, remove) and its params. */
/** Re-renders only when its device or info changes (memoLatest): edits elsewhere skip the card. */
export const DeviceCard = memoLatest(DeviceCardView, "DeviceCard");

/** Scrolls the rack sideways until the card shows: all of it, or its start when it is wider than the rack. */
export function reveal(card: HTMLElement) {
  const rack = card.parentElement;
  if (!rack) return;
  const r = rack.getBoundingClientRect();
  const c = card.getBoundingClientRect();
  const pad = 6;
  if (c.left < r.left + pad || c.width > r.width - 2 * pad) rack.scrollLeft += c.left - r.left - pad;
  else if (c.right > r.right - pad) rack.scrollLeft += c.right - r.right + pad;
}

function DeviceCardView({ device, info, role, index = 0, count = 0, selected, onDropDevice, onSwap }: DeviceCardProps) {
  const run = useStudio((s) => s.run);
  const select = useStudio((s) => s.select);
  const devices = useStudio((s) => s.devices);
  const setError = useStudio((s) => s.setError);
  const [folded, setFolded] = useState(false);
  const [filter, setFilter] = useState("");
  const [closedGroups, setClosedGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [dropSide, setDropSide] = useState<"before" | "after" | null>(null);
  const [, setCopiedTick] = useState(0);
  const hasFace = !!info && !!faceFor(info);
  const [knobs, setKnobs] = useState(() => knobKinds().has(device.kind));
  const showFace = hasFace && !knobs;
  const usual = useUsual(device.kind);
  const ab = abHeard(useAb(device.id), device, info);
  const applyAb = (step: typeof abSwitch) => {
    if (!info) return;
    const { ab: next, command } = step(ab, device, info);
    setAb(device.id, next);
    if (command) void run(command);
  };

  // Selected from elsewhere (just added, an insert in the mixer, the arrow keys): bring it in view.
  // A press on the card itself leaves the rack where it is, so nothing moves under the pointer.
  const card = useRef<HTMLDivElement>(null);
  const pressed = useRef(false);
  useEffect(() => {
    if (selected && !pressed.current && card.current) reveal(card.current);
    pressed.current = false;
  }, [selected]);

  // Saved ones come and go.
  useUserPresets((s) => s.list);
  const presets = presetsOf(info);
  const yours = presets.filter((p) => p.data);
  const current = info ? matchingPreset(device, info) : "";
  const isEffect = role === "effect";
  const missing = useStudio((s) => isMissing(device, s.devices));
  const hosted = isHostedKind(device.kind) && !missing;
  const openEditor = () => api.plugins.editor(device.id, true).catch((e: unknown) => toast(editorTrouble(device.name || info?.name || "The plugin", errorText(e)), "error"));

  const moveTo = (target: Record<string, number>) => {
    const cmd = info && setParamsCommand(device, info, target);
    if (cmd) void run(cmd);
  };

  const applyPreset = (name: string, how: "preset_load" | "preset_browse" = "preset_load") => {
    if (!info) return;
    const preset = name === "" ? null : presets.find((p) => p.name === name) ?? null;
    const cmds = presetCommands(device, info, preset);
    if (cmds.length) void run(...cmds);
    if (preset) noteEvent(how, how === "preset_load" ? { device: device.id, kind: device.kind, preset: preset.name } : { kind: device.kind, preset: preset.name });
  };

  const option = (p: Preset) => (
    <option key={p.name} value={p.name}>
      {p.name}
    </option>
  );

  return (
    <div
      ref={card}
      data-device={device.id}
      className={`rack-card${selected ? " is-selected" : ""}${device.bypass ? " is-bypassed" : ""}${dropSide ? ` drop-${dropSide}` : ""}`}
      onPointerDown={() => {
        if (selected) return;
        pressed.current = true;
        select({ selectedDevice: device.id });
      }}
      onDragOver={(e) => {
        // A multisampler takes a SoundFont or SFZ anywhere on its card.
        if (device.kind === "synth.multisampler") {
          if (isSourceDrag(e.dataTransfer)) e.preventDefault();
          return;
        }
        if (!isEffect || !e.dataTransfer.types.includes(DRAG_TYPE)) return;
        e.preventDefault();
        const r = e.currentTarget.getBoundingClientRect();
        setDropSide(e.clientX < r.left + r.width / 2 ? "before" : "after");
      }}
      onDragLeave={() => setDropSide(null)}
      onDrop={(e) => {
        if (device.kind === "synth.multisampler") {
          const lib = isSourceDrag(e.dataTransfer) ? libraryDrop(e.dataTransfer) : null;
          if (!lib) return;
          e.preventDefault();
          loadLibraryDrop(device.id, lib, setError);
          return;
        }
        const dragged = Number(e.dataTransfer.getData(DRAG_TYPE));
        const side = dropSide;
        setDropSide(null);
        if (!isEffect || !dragged || !side) return;
        e.preventDefault();
        onDropDevice?.(dragged, side === "before" ? index : index + 1);
      }}
    >
      <div
        className="rack-card-head"
        draggable={isEffect}
        onDragStart={(e) => {
          e.dataTransfer.setData(DRAG_TYPE, String(device.id));
          e.dataTransfer.effectAllowed = "move";
        }}
        title={info?.description}
        onContextMenu={(e) => {
          if ((e.target as HTMLElement).closest("select, input")) return;
          e.preventDefault();
          const ctx = { device, info, isEffect, index, count, presets, current };
          openContextMenu(e.clientX, e.clientY, deviceMenu(ctx, { run: (...c) => void run(...c), applyPreset, moveTo, savePreset: () => askSavePreset(device) }));
        }}
      >
        <Learnable target={{ type: "bypass", device: device.id }} altClick={false}>
          <Toggle
            on={!device.bypass}
            label="⏻"
            color="var(--ok)"
            title={device.bypass ? "Bypassed: click to enable" : "On: click to bypass"}
            onChange={(on) => void run({ type: "set_bypass", device: device.id, bypass: !on })}
          />
        </Learnable>
        <button className="rack-fold" title={folded ? "Expand" : "Collapse"} onClick={() => setFolded(!folded)}>
          {folded ? "▸" : "▾"}
        </button>
        <span className="rack-card-name">{device.name}</span>
        {info && info.name !== device.name && <span className="rack-card-kind">{info.name}</span>}
        <span className="rack-spacer" />
        <CpuShare scope={{ device: device.id }} className="rack-cpu" />
        {isEffect && (info?.sidechain || device.sidechain != null) && <SidechainPicker device={device} />}
        {role === "instrument" && onSwap && (
          <DevicePicker devices={devices} role="instrument" label="⇄" title="Replace the instrument" current={device.kind} className="rack-swap" onPick={(k) => k !== device.kind && onSwap(k)} />
        )}
        {presets.length > 0 && (
          <span className="rack-presets">
            <button className="rack-btn" title="Previous preset" onClick={() => applyPreset(stepPreset(presets, current, -1)?.name ?? "", "preset_browse")}>
              <Icon name="chevronLeft" size={12} />
            </button>
            <select
              className="w-select"
              value={current}
              title="Presets"
              aria-label={`${device.name} preset`}
              onFocus={() => void loadUserPresets()}
              onChange={(e) => applyPreset(e.target.value)}
              onKeyDown={(e) => e.stopPropagation()}
            >
              <option value="">{current || !info?.params.some((p) => isChanged(device, p)) ? "Init" : "— edited —"}</option>
              {yours.length > 0 && <optgroup label="Yours">{yours.map(option)}</optgroup>}
              {yours.length > 0 ? <optgroup label="Factory">{presets.filter((p) => !p.data).map(option)}</optgroup> : presets.map(option)}
            </select>
            <button className="rack-btn" title="Next preset" onClick={() => applyPreset(stepPreset(presets, current, 1)?.name ?? "", "preset_browse")}>
              <Icon name="chevronRight" size={12} />
            </button>
          </span>
        )}
        {info && (
          <>
            <button className="rack-btn" title="Randomise (keeps output levels)" onClick={() => moveTo(randomValues(info, device))}>
              <Icon name="dice" size={12} />
            </button>
            <button
              className="rack-btn"
              title="Copy settings"
              onClick={() => {
                copied = { kind: device.kind, params: Object.fromEntries(info.params.map((p) => [p.id, paramValue(device, p)])) };
                setCopiedTick((n) => n + 1);
              }}
            >
              <Icon name="copy" size={12} />
            </button>
            <button
              className="rack-btn"
              title={copied?.kind === device.kind ? "Paste settings" : "Paste settings (copy from a device of this kind first)"}
              disabled={copied?.kind !== device.kind}
              onClick={() => copied && moveTo(copied.params)}
            >
              <Icon name="paste" size={12} />
            </button>
          </>
        )}
        {info && info.params.length > 0 && (
          <span className="rack-ab" role="group" aria-label={`${device.name} A/B compare`}>
            {(["a", "b"] as const).map((slot) => (
              <button
                key={slot}
                className={`rack-btn rack-ab-slot${ab.active === slot ? " is-active" : ""}`}
                title={ab.active === slot ? `Editing ${slot.toUpperCase()}` : `Switch to ${slot.toUpperCase()} (keeps ${ab.active.toUpperCase()} as it is now)`}
                aria-pressed={ab.active === slot}
                onClick={() => ab.active !== slot && applyAb(abSwitch)}
              >
                {slot.toUpperCase()}
              </button>
            ))}
            <button className="rack-btn" title="Copy A→B" onClick={() => applyAb(abCopyAToB)}>
              A→B
            </button>
          </span>
        )}
        {isEffect && (
          <>
            <button className="rack-btn" title="Move left" disabled={index === 0} onClick={() => void run({ type: "move_effect", device: device.id, index: index - 1 })}>
              <Icon name="arrowLeft" size={12} />
            </button>
            <button className="rack-btn" title="Move right" disabled={index >= count - 1} onClick={() => void run({ type: "move_effect", device: device.id, index: index + 1 })}>
              <Icon name="arrowRight" size={12} />
            </button>
          </>
        )}
        {hasFace && (
          <button
            className="rack-btn"
            title={showFace ? "Show all parameters as knobs" : "Show the editor panel"}
            aria-pressed={!showFace}
            onClick={() => {
              setKnobs(showFace);
              setKnobKind(device.kind, showFace);
            }}
          >
            {showFace ? "◎" : "▦"}
          </button>
        )}
        {hosted && (
          <button
            className="rack-btn"
            title="Open the plugin's own window"
            aria-label="Open the plugin's editor"
            onClick={() => void openEditor()}
          >
            <Icon name="window" size={12} />
          </button>
        )}
        <button className="rack-btn" title="Reset all to defaults" disabled={!info || !info.params.some((p) => isChanged(device, p))} onClick={() => info && moveTo(presetValues(info, null))}>
          <Icon name="reset" size={12} />
        </button>
        <button className="rack-btn rack-remove" title={isEffect ? "Remove effect" : "Remove instrument"} onClick={() => void run({ type: "remove_device", device: device.id })}>
          <Icon name="close" size={12} />
        </button>
      </div>
      {hosted && <PluginCrashStrip device={device} />}
      {hosted && <PluginSandboxSwitch device={device} />}
      {hosted && device.kind.startsWith("vst3:") && <Vst3PresetPicker device={device} />}
      {!folded && info && <MacroStrip device={device} info={info} />}
      {!folded && (
        <LearnDevice.Provider value={device.id}>
          <div className="rack-card-body">
            {info && info.params.length === 0 && Object.keys(device.data ?? {}).length === 0 && <div className="muted">No parameters.</div>}
            {info && <DeviceViewStrip device={device} info={info} value={(p) => paramValue(device, p)} setMany={moveTo} />}
            {info && showFace && (
              <DeviceFace
                device={device}
                info={info}
                value={(p) => paramValue(device, p)}
                set={(p, value) => void run({ type: "set_param", device: device.id, param: p.id, value })}
                setMany={moveTo}
                usual={(p) => usual[p.id]}
                control={(p, size, draw) => <AutoParam key={p.id} device={device} info={info} param={p} size={size} usual={usual[p.id]} draw={draw} />}
              />
            )}
            {info && !showFace && info.params.length > 0 && (
              <KnobGroups
                device={device}
                info={info}
                usual={usual}
                filter={filter}
                setFilter={setFilter}
                closed={closedGroups}
                setClosed={setClosedGroups}
                moveTo={moveTo}
                onCommit={(p, value) => void run({ type: "set_param", device: device.id, param: p.id, value })}
              />
            )}
            {!info && missing && <Missing device={device} isEffect={isEffect} />}
            <MidiOutPort device={device} />
            {!missing && <DataFields device={device} face={info && showFace ? (faceFor(info)?.face ?? null) : null} />}
          </div>
        </LearnDevice.Provider>
      )}
    </div>
  );
}

interface KnobGroupsProps {
  device: Device;
  info: DeviceInfo;
  usual: Record<string, number | undefined>;
  filter: string;
  setFilter: (q: string) => void;
  closed: ReadonlySet<string>;
  setClosed: (s: ReadonlySet<string>) => void;
  moveTo: (target: Record<string, number>) => void;
  onCommit: (p: ParamInfo, value: number) => void;
}

/** More controls than one look takes in: only then a search box and the fold button earn their column. */
const MANY = 24;

/**
 * The knob view: a filter box (devices with many params), fold/unfold of every group,
 * a dot on each param changed from its default, and Alt-click on a group or a param's
 * label to move it back to its defaults (one command).
 */
function KnobGroups({ device, info, usual, filter, setFilter, closed, setClosed, moveTo, onCommit }: KnobGroupsProps) {
  const all = groupParams(info.params);
  const shown = filterGroups(all, filter);
  const filtering = filter.trim() !== "";
  const named = all.filter((g) => g.name).map((g) => g.name);
  const allClosed = named.length > 0 && named.every((n) => closed.has(n));
  const toggle = (name: string) => {
    const next = new Set(closed);
    if (next.has(name)) next.delete(name);
    else next.add(name);
    setClosed(next);
  };
  const groups = useRef<HTMLDivElement>(null);
  const width = useLines(groups, shown.map((g) => g.name).join("|"));
  return (
    <>
      {info.params.length > MANY && (
        <div className="rack-tools">
          <input
            className="rack-filter"
            type="search"
            placeholder="Filter…"
            aria-label={`Filter ${device.name} parameters`}
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === "Escape") setFilter("");
            }}
          />
          {named.length > 1 && (
            <button className="rack-btn" title={allClosed ? "Expand all groups" : "Collapse all groups"} onClick={() => setClosed(allClosed ? new Set() : new Set(named))}>
              {allClosed ? "⊞" : "⊟"}
            </button>
          )}
        </div>
      )}
      {filtering && shown.length === 0 && <div className="muted">No parameter matches “{filter}”.</div>}
      <div ref={groups} className={`rack-groups${width ? " is-wrapped" : ""}`} style={{ width }}>
        {shown.map((g) => {
          const open = filtering || !g.name || !closed.has(g.name);
          const changed = g.params.filter((p) => isChanged(device, p)).length;
          return (
            <div className={`rack-group${open ? "" : " is-closed"}`} key={g.name}>
              {g.name && (
                <button
                  className="rack-group-name"
                  aria-expanded={open}
                  title={`${open ? "Collapse" : "Expand"}${changed ? `; Alt-click resets ${changed} changed` : ""}`}
                  onClick={(e) => {
                    if (e.altKey) moveTo(defaultsOf(g.params));
                    else if (!filtering) toggle(g.name);
                  }}
                >
                  {open ? "▾" : "▸"} {g.name}
                  {changed > 0 && <span className="rack-changed-count">{changed}</span>}
                </button>
              )}
              {open && (
                <div className="rack-group-params">
                  {g.params.map((p) => (
                    <div
                      key={p.id}
                      className={`rack-param${isChanged(device, p) ? " is-changed" : ""}`}
                      title={isChanged(device, p) ? `${p.name}: changed (Alt-click to reset)` : p.name}
                      onClickCapture={(e) => {
                        if (!e.altKey) return;
                        e.preventDefault();
                        e.stopPropagation();
                        if (isChanged(device, p)) onCommit(p, p.default);
                      }}
                    >
                      <AutoParam device={device} info={info} param={p} usual={usual[p.id]} />
                    </div>
                  ))}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </>
  );
}

/** A device the studio cannot load: what that means, and its stored values when asked for. */
function Missing({ device, isEffect }: { device: Device; isEffect: boolean }) {
  const run = useStudio((s) => s.run);
  const [open, setOpen] = useState(false);
  const entries = Object.entries(device.params);
  return (
    <div className="rack-group rack-missing">
      <strong title={device.kind}>{missingWord(device.kind)}</strong>
      <span>{missingEffect(!isEffect)} Its settings stay in the song.</span>
      {isHostedKind(device.kind) && (
        <button title="After installing it: look in the plugin folders again" onClick={() => void rescanPlugins()}>
          Look again
        </button>
      )}
      {entries.length > 0 && (
        <button className="rack-group-name" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "▾" : "▸"} Stored settings
        </button>
      )}
      {open && (
        <div className="rack-unknown">
          {entries.map(([id, v]) => (
            <label key={id} className="rack-unknown-row">
              <span>{id}</span>
              <NumberDrag value={v} step={0.01} pixelsPerStep={2} width={64} onCommit={(value) => void run({ type: "set_param", device: device.id, param: id, value })} />
            </label>
          ))}
        </div>
      )}
    </div>
  );
}

/** String values a device keeps (a sampler's sample path): editable as text. */
function DataFields({ device, face }: { device: Device; face: FaceKind | null }) {
  const run = useStudio((s) => s.run);
  const fields = dataFields(device, face);
  if (!fields.length) return null;
  return (
    <div className="rack-group">
      <div className="rack-group-name">More</div>
      {fields.map(({ key, label, value }) => {
        const save = (next: string) => next !== value && void run({ type: "set_device_data", device: device.id, key, value: next });
        const text = (error?: string) =>
          // One line would join a pattern's lines, and leaving the field would save that.
          value.includes("\n") ? (
            <textarea className="rack-data" rows={3} wrap="off" defaultValue={value} key={value} title={error} onKeyDown={(e) => e.stopPropagation()} onBlur={(e) => save(e.target.value)} />
          ) : (
            <input
              className="rack-data"
              defaultValue={value}
              key={value}
              title={error}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === "Enter") (e.target as HTMLInputElement).blur();
              }}
              onBlur={(e) => save(e.target.value)}
            />
          );
        const presetDropdown = device.kind === "synth.multisampler" && key === "sf2_preset" && !!device.data.sf2;
        return (
          <label key={key} className="rack-data-row" title={value}>
            <span>{label}</span>
            {presetDropdown ? <Sf2PresetField device={device} value={value} fallback={text} /> : text()}
          </label>
        );
      })}
    </div>
  );
}
