import { useEffect, useState } from "react";
import type { DeviceInfo, Id } from "../../api/types";
import { DevicePicker, noteEvent, Toggle } from "../../components";
import { useShortcuts, type Shortcut } from "../../shortcuts";
import { useAutomationWrite } from "../../automation/live";
import { useStudio } from "../../store";
import { ChainMacros } from "./ChainMacros";
import { DeviceCard } from "./DeviceCard";
import { chainOf, ownerOf } from "./helpers";
import { bypassCommand, moveCommand, neighbour, presetStep, selectedIn } from "./keys";
import "./rack.css";
import { Connecting, EmptyState } from "../../components/EmptyState";

/** The selected track's (or master's) instrument and effect chain, as a rack of device cards. */
export function DeviceRack() {
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const selectedDevice = useStudio((s) => s.selectedDevice);
  const select = useStudio((s) => s.select);
  const run = useStudio((s) => s.run);
  const [master, setMaster] = useState(false);

  // A device selected elsewhere (the mixer's inserts) brings its chain into the rack.
  useEffect(() => {
    if (!project || selectedDevice === null) return;
    const owner = ownerOf(project, selectedDevice);
    if (owner === null) setMaster(true);
    else if (owner !== undefined) {
      setMaster(false);
      if (owner !== useStudio.getState().selectedTrack) select({ selectedTrack: owner });
    }
  }, [project, selectedDevice, select]);
  // Picking a track elsewhere (playlist, mixer) leaves the master view.
  useEffect(() => {
    if (selectedTrack !== null) setMaster(false);
  }, [selectedTrack]);

  const chainNow = project ? chainOf(project, master ? null : selectedTrack) : null;
  const current = chainNow ? selectedIn(chainNow, selectedDevice) : null;
  const go = (dir: 1 | -1) => {
    const d = chainNow && neighbour(chainNow, selectedDevice, dir);
    if (d) select({ selectedDevice: d.id });
  };
  const move = (dir: 1 | -1) => {
    const cmd = chainNow && current && moveCommand(chainNow, current.id, dir);
    if (cmd) void run(cmd);
  };
  const preset = (dir: 1 | -1) => {
    const step = current && presetStep(current, devices.find((d) => d.kind === current.kind), dir);
    if (!step || !current) return;
    void run(step.command);
    noteEvent("preset_browse", { kind: current.kind, preset: step.preset });
  };
  const shortcuts: Shortcut[] = (
    [
      { keys: "ArrowLeft", label: "Previous device", repeat: true, run: () => go(-1) },
      { keys: "ArrowRight", label: "Next device", repeat: true, run: () => go(1) },
      { keys: "Alt+ArrowLeft", label: "Move the effect earlier", run: () => move(-1) },
      { keys: "Alt+ArrowRight", label: "Move the effect later", run: () => move(1) },
      { keys: "B", label: "Bypass / enable the device", run: () => current && void run(bypassCommand(current)) },
      { keys: "[", label: "Previous preset", repeat: true, run: () => preset(-1) },
      { keys: "]", label: "Next preset", repeat: true, run: () => preset(1) },
    ] as Shortcut[]
  ).map((s) => ({ ...s, group: "Device rack" }));
  useShortcuts("rack", shortcuts);

  if (!project) {
    return (
      <div className="panel rack">
        <div className="panel-title">Device rack</div>
        <Connecting />
      </div>
    );
  }

  const chain = chainOf(project, master ? null : selectedTrack);
  const info = (kind: string): DeviceInfo | undefined => devices.find((d) => d.kind === kind);
  const onDrop = (dragged: Id, index: number) => {
    if (!chain) return;
    const from = chain.effects.findIndex((d) => d.id === dragged);
    if (from < 0) return;
    const to = from < index ? index - 1 : index;
    if (to !== from) void run({ type: "move_effect", device: dragged, index: to });
  };

  return (
    <div
      className="panel rack"
      tabIndex={0}
      onKeyDown={(e) => {
        if ((e.key === "Delete" || e.key === "Backspace") && selectedDevice !== null && chain) {
          const inChain = chain.instrument?.id === selectedDevice || chain.effects.some((d) => d.id === selectedDevice);
          if (inChain) {
            e.preventDefault();
            void run({ type: "remove_device", device: selectedDevice });
          }
        }
      }}
    >
      <div className="panel-title rack-title">
        <span>Device rack</span>
        <select
          className="w-select rack-target"
          aria-label="Show the devices of"
          value={master ? "master" : selectedTrack ?? ""}
          onChange={(e) => {
            if (e.target.value === "master") setMaster(true);
            else {
              setMaster(false);
              select({ selectedTrack: Number(e.target.value) });
            }
          }}
          onKeyDown={(e) => e.stopPropagation()}
        >
          {!master && selectedTrack === null && <option value="">Select a track…</option>}
          {project.tracks.map((t) => (
            <option key={t.id} value={t.id}>
              {t.name}
            </option>
          ))}
          <option value="master">Master</option>
        </select>
        {chain && <span className="rack-chip" style={{ background: chain.color }} />}
        {chain && (master || selectedTrack !== null) && <ChainMacros track={chain.track} />}
        <span className="rack-spacer" />
        <WriteToggle />
      </div>
      {!chain ? (
        <EmptyState glyph="⧉" title="No track selected" hint="Select a track (or Master) to see its instrument and effects." />
      ) : (
        <div className="rack-chain">
          {chain.canHoldInstrument &&
            (chain.instrument ? (
              <DeviceCard
                device={chain.instrument}
                info={info(chain.instrument.kind)}
                role="instrument"
                selected={selectedDevice === chain.instrument.id}
                onSwap={(kind) => chain.track !== null && void run({ type: "set_instrument", track: chain.track, kind, name: null })}
              />
            ) : (
              <AddSlot
                label="+ Instrument"
                devices={devices}
                role="instrument"
                onPick={(kind) => chain.track !== null && void run({ type: "set_instrument", track: chain.track, kind, name: null })}
              />
            ))}
          {chain.effects.map((d, i) => (
            <DeviceCard
              key={d.id}
              device={d}
              info={info(d.kind)}
              role="effect"
              index={i}
              count={chain.effects.length}
              selected={selectedDevice === d.id}
              onDropDevice={onDrop}
            />
          ))}
          <AddSlot
            label="+ Effect"
            devices={devices}
            role="effect"
            onPick={(kind) => void run({ type: "add_effect", track: chain.track, kind, name: null, index: null })}
          />
          {!chain.instrument && chain.effects.length === 0 && (
            <div className="rack-empty-hint">
              Nothing on {chain.name} yet: add {chain.canHoldInstrument ? "an instrument or an effect" : "an effect"} with the + button, or
              double-click one in the browser.
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function AddSlot({ label, devices, role, onPick }: { label: string; devices: DeviceInfo[]; role: DeviceInfo["role"]; onPick: (kind: string) => void }) {
  return (
    <div className="rack-add">
      <DevicePicker
        devices={devices}
        role={role}
        label={label}
        title={role === "effect" ? "Add an effect at the end of the chain" : "Choose an instrument"}
        onPick={onPick}
      />
    </div>
  );
}

/** Arms automation "write": knob moves during playback record into lanes. */
function WriteToggle() {
  const armed = useAutomationWrite((s) => s.armed);
  const setArmed = useAutomationWrite((s) => s.setArmed);
  return (
    <Toggle
      on={armed}
      label="Write"
      wide
      color="var(--arm)"
      title={
        armed
          ? "Automation write armed: knob moves while playing are recorded into their lanes (one undo step per move). Click to disarm."
          : "Automation write: when armed, moving a knob while playing records it into its automation lane instead of setting the device"
      }
      onChange={setArmed}
    />
  );
}
