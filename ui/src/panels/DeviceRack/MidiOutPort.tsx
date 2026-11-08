import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { Device, MidiOutputs } from "../../api/types";
import { useStudio } from "../../store";

/** Device kinds that play hardware over MIDI and take a `port` (studio-synths `external.rs`). */
export const MIDI_OUT_KINDS = ["synth.external"];

/** The output port an external instrument plays: a list of the studio's MIDI outputs. */
export function MidiOutPort({ device }: { device: Device }) {
  return MIDI_OUT_KINDS.includes(device.kind) ? <PortPicker device={device} /> : null;
}

function PortPicker({ device }: { device: Device }) {
  const run = useStudio((s) => s.run);
  const [outs, setOuts] = useState<MidiOutputs | null>(null);
  const port = device.data?.port ?? "";
  useEffect(() => {
    let live = true;
    api.io
      .midiOutputs()
      .then((o) => live && setOuts(o))
      .catch(() => live && setOuts({ ports: [], open: [] }));
    return () => {
      live = false;
    };
  }, []);
  const ports = outs?.ports ?? [];
  const missing = port !== "" && !ports.some((p) => p.id === port);
  return (
    <div className="rack-group">
      <div className="rack-group-name">MIDI Output</div>
      <label className="rack-data-row" title="The hardware port this track plays">
        <span>port</span>
        <select
          className="rack-data"
          value={port}
          onChange={(e) => void run({ type: "set_device_data", device: device.id, key: "port", value: e.target.value })}
        >
          <option value="">(none)</option>
          {missing && <option value={port}>{port} (not connected)</option>}
          {ports.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
      </label>
    </div>
  );
}
