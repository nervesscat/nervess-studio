import { useEffect, useState } from "react";
import type { DeviceInfo, Id } from "../../api/types";
import { useStudio } from "../../store";
import { DeviceCard } from "./DeviceCard";
import { byCategory, chainOf, ownerOf } from "./helpers";
import "./rack.css";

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

  if (!project) {
    return (
      <div className="panel rack">
        <div className="panel-title">Device rack</div>
        <div className="muted">Connecting to the studio…</div>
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
      </div>
      {!chain ? (
        <div className="muted">Select a track (or Master) to see its devices.</div>
      ) : (
        <div className="rack-chain">
          {chain.canHoldInstrument &&
            (chain.instrument ? (
              <DeviceCard
                device={chain.instrument}
                info={info(chain.instrument.kind)}
                role="instrument"
                selected={selectedDevice === chain.instrument.id}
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
        </div>
      )}
    </div>
  );
}

function AddSlot({ label, devices, role, onPick }: { label: string; devices: DeviceInfo[]; role: DeviceInfo["role"]; onPick: (kind: string) => void }) {
  const groups = byCategory(devices, role);
  return (
    <div className="rack-add">
      <select
        className="w-select"
        value=""
        title={role === "effect" ? "Add an effect at the end of the chain" : "Choose an instrument"}
        onChange={(e) => e.target.value && onPick(e.target.value)}
        onKeyDown={(e) => e.stopPropagation()}
        disabled={groups.length === 0}
      >
        <option value="">{label}</option>
        {groups.map(([cat, ds]) => (
          <optgroup key={cat} label={cat}>
            {ds.map((d) => (
              <option key={d.kind} value={d.kind} title={d.description}>
                {d.name}
              </option>
            ))}
          </optgroup>
        ))}
      </select>
    </div>
  );
}
