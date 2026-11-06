import { useState } from "react";
import type { Device, DeviceInfo, Id } from "../../api/types";
import { ParamControl, Toggle, noteEvent } from "../../components";
import { useStudio } from "../../store";
import { byCategory, groupParams, matchingPreset, paramValue, presetsOf, presetValues, setParamsCommand } from "./helpers";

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
}

const DRAG_TYPE = "application/x-nervess-device";

/** One device in the rack: header (power, name, presets, order, reset, remove) and its params. */
export function DeviceCard({ device, info, role, index = 0, count = 0, selected, onDropDevice }: DeviceCardProps) {
  const run = useStudio((s) => s.run);
  const select = useStudio((s) => s.select);
  const devices = useStudio((s) => s.devices);
  const [folded, setFolded] = useState(false);
  const [dropSide, setDropSide] = useState<"before" | "after" | null>(null);

  const presets = presetsOf(info);
  const current = info ? matchingPreset(device, info) : "";
  const isEffect = role === "effect";

  const applyPreset = (name: string) => {
    if (!info) return;
    const preset = name === "" ? null : presets.find((p) => p.name === name) ?? null;
    const cmd = setParamsCommand(device, info, presetValues(info, preset));
    if (cmd) void run(cmd);
    if (preset) noteEvent("preset_load", { device: device.id, kind: device.kind, preset: preset.name });
  };

  return (
    <div
      className={`rack-card${selected ? " is-selected" : ""}${device.bypass ? " is-bypassed" : ""}${dropSide ? ` drop-${dropSide}` : ""}`}
      onPointerDown={() => !selected && select({ selectedDevice: device.id })}
      onDragOver={(e) => {
        if (!isEffect || !e.dataTransfer.types.includes(DRAG_TYPE)) return;
        e.preventDefault();
        const r = e.currentTarget.getBoundingClientRect();
        setDropSide(e.clientX < r.left + r.width / 2 ? "before" : "after");
      }}
      onDragLeave={() => setDropSide(null)}
      onDrop={(e) => {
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
      >
        <Toggle
          on={!device.bypass}
          label="⏻"
          color="var(--ok)"
          title={device.bypass ? "Bypassed: click to enable" : "On: click to bypass"}
          onChange={(on) => void run({ type: "set_bypass", device: device.id, bypass: !on })}
        />
        <button className="rack-fold" title={folded ? "Expand" : "Collapse"} onClick={() => setFolded(!folded)}>
          {folded ? "▸" : "▾"}
        </button>
        <span className="rack-card-name">{device.name}</span>
        {info && info.name !== device.name && <span className="rack-card-kind">{info.name}</span>}
        <span className="rack-spacer" />
        {role === "instrument" && (
          <InstrumentSwap current={device.kind} devices={devices} onPick={(kind) => {
            const track = useStudio.getState().project?.tracks.find((t) => t.instrument?.id === device.id);
            if (track) void run({ type: "set_instrument", track: track.id, kind, name: null });
          }} />
        )}
        {presets.length > 0 && (
          <select
            className="w-select rack-presets"
            value={current}
            title="Presets"
            onChange={(e) => applyPreset(e.target.value)}
            onKeyDown={(e) => e.stopPropagation()}
            onFocus={() => noteEvent("preset_browse", { kind: device.kind, preset: current })}
          >
            <option value="">{current ? "Init" : "— edited —"}</option>
            {presets.map((p) => (
              <option key={p.name} value={p.name}>
                {p.name}
              </option>
            ))}
          </select>
        )}
        {isEffect && (
          <>
            <button className="rack-btn" title="Move left" disabled={index === 0} onClick={() => void run({ type: "move_effect", device: device.id, index: index - 1 })}>
              ◂
            </button>
            <button className="rack-btn" title="Move right" disabled={index >= count - 1} onClick={() => void run({ type: "move_effect", device: device.id, index: index + 1 })}>
              ▸
            </button>
          </>
        )}
        <button
          className="rack-btn"
          title="Reset to defaults"
          disabled={!info}
          onClick={() => {
            const cmd = info && setParamsCommand(device, info, presetValues(info, null));
            if (cmd) void run(cmd);
          }}
        >
          ↺
        </button>
        <button className="rack-btn rack-remove" title={isEffect ? "Remove effect" : "Remove instrument"} onClick={() => void run({ type: "remove_device", device: device.id })}>
          ✕
        </button>
      </div>
      {!folded && (
        <div className="rack-card-body">
          {!info && <div className="muted">Unknown device kind “{device.kind}”.</div>}
          {info && info.params.length === 0 && <div className="muted">No parameters.</div>}
          {info &&
            groupParams(info.params).map((g) => (
              <div className="rack-group" key={g.name}>
                {g.name && <div className="rack-group-name">{g.name}</div>}
                <div className="rack-group-params">
                  {g.params.map((p) => (
                    <ParamControl
                      key={p.id}
                      param={p}
                      value={paramValue(device, p)}
                      onCommit={(value) => void run({ type: "set_param", device: device.id, param: p.id, value })}
                    />
                  ))}
                </div>
              </div>
            ))}
        </div>
      )}
    </div>
  );
}

function InstrumentSwap({ current, devices, onPick }: { current: string; devices: DeviceInfo[]; onPick: (kind: string) => void }) {
  return (
    <select
      className="w-select rack-swap"
      value={current}
      title="Replace the instrument"
      onChange={(e) => e.target.value !== current && onPick(e.target.value)}
      onKeyDown={(e) => e.stopPropagation()}
    >
      {!devices.some((d) => d.kind === current) && <option value={current}>{current}</option>}
      {byCategory(devices, "instrument").map(([cat, ds]) => (
        <optgroup key={cat} label={cat}>
          {ds.map((d) => (
            <option key={d.kind} value={d.kind}>
              {d.name}
            </option>
          ))}
        </optgroup>
      ))}
    </select>
  );
}
