import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { InputRoute, IoStatus, MidiOutputs, MidiPort } from "../../api/types";
import { NumberDrag, Select } from "../../components";
import { useStudio } from "../../store";

const st = useStudio.getState;
const call = (f: () => Promise<IoStatus>) => void st().ioCall(f);

/** The route an input has when none was set: everything through, unchanged. */
export const PLAIN_ROUTE: InputRoute = { channels: [], block: [], channel: null, transpose: 0, thru: null };

/** A short line saying what a route does ("ch 2 → 1 · −12 st · thru Juno"), empty when plain. */
export function describeRoute(r: InputRoute | undefined): string {
  if (!r) return "";
  const parts: string[] = [];
  if (r.channels.length) parts.push(`ch ${r.channels.join(",")} only`);
  if (r.channel !== null) parts.push(`→ ch ${r.channel}`);
  if (r.transpose) parts.push(`${r.transpose > 0 ? "+" : "−"}${Math.abs(r.transpose)} st`);
  if (r.block.length) parts.push(`no ${r.block.join(", ").replace(/_/g, " ")}`);
  if (r.thru) parts.push(`thru ${r.thru}`);
  return parts.join(" · ");
}

/** The MIDI Time Code rates the studio can send (the API's names; "" is off). */
export const MTC_OPTIONS = [
  { value: "", label: "Off" },
  { value: "24", label: "24 fps" },
  { value: "25", label: "25 fps" },
  { value: "29.97", label: "29.97 drop" },
  { value: "30", label: "30 fps" },
];

/** Loads the MIDI output list once (an older studio without it answers nothing). */
function useOutputs(): MidiOutputs | null {
  const [outs, setOuts] = useState<MidiOutputs | null>(null);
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
  return outs;
}

/** One input's remap, transpose and thru, inline in its row. */
export function RouteControls({ port }: { port: MidiPort }) {
  const outs = useOutputs();
  const route = port.route ?? PLAIN_ROUTE;
  const set = (patch: Partial<InputRoute>) => call(() => api.io.setInputRoute(port.id, { ...route, ...patch }));
  const channels = [{ value: 0, label: "Ch as sent" }, ...Array.from({ length: 16 }, (_, i) => ({ value: i + 1, label: `→ Ch ${i + 1}` }))];
  const thru = [{ value: "", label: "No thru" }, ...(outs?.ports ?? []).map((p) => ({ value: p.id, label: `Thru ${p.name}` }))];
  return (
    <span className="io-inline" title={describeRoute(route) || "Everything through, unchanged"}>
      <Select<number> value={route.channel ?? 0} options={channels} width={84} title="Move every message to one channel" onChange={(c) => set({ channel: c || null })} />
      <NumberDrag value={route.transpose} min={-48} max={48} step={1} width={44} title="Transpose notes (semitones)" format={(v) => (v > 0 ? `+${v}` : String(v))} onCommit={(v) => set({ transpose: v })} />
      <Select<string> value={route.thru ?? ""} options={thru} width={110} title="Echo this input to a MIDI output" onChange={(t) => set({ thru: t || null })} />
    </span>
  );
}

/** MIDI clock: follow an input as master, and send the studio's clock to an output. */
export function MidiSync({ io }: { io: IoStatus }) {
  const outs = useOutputs();
  const inputs = [{ value: "", label: "Internal" }, ...io.midi_inputs.filter((p) => p.connected).map((p) => ({ value: p.id, label: p.name }))];
  const outputs = [{ value: "", label: "Off" }, ...(outs?.ports ?? []).map((p) => ({ value: p.id, label: p.name }))];
  const master = io.clock_in;
  return (
    <section className="io-col">
      <div className="io-head">
        <span>MIDI sync</span>
      </div>
      <div className="io-grid io-grid-sync">
        <span className="io-label">Clock source</span>
        <div className="io-inline">
          <Select<string> value={master?.port ?? ""} options={inputs} title="Follow an input's MIDI clock, Start / Stop and Song Position" onChange={(p) => call(() => api.io.setClockIn(p || null))} />
          {master && (
            <Select<string>
              value={master.timecode ? "timecode" : "clock"}
              options={[
                { value: "clock", label: "MIDI clock" },
                { value: "timecode", label: "MIDI Time Code" },
              ]}
              width={120}
              title="Follow the master's MIDI clock, or its MIDI Time Code (the position of the timecode, with its own start and stop)"
              onChange={(m) => call(() => api.io.setTimecodeIn(m === "timecode"))}
            />
          )}
          {master && (
            <span className="io-last" data-testid="clock-in-state">
              {master.bpm !== null ? `${master.bpm.toFixed(1)} BPM` : "no clock"} · {master.running ? "running" : "stopped"}
            </span>
          )}
        </div>
        <span className="io-label">Send clock to</span>
        <div className="io-inline">
          <Select<string> value={io.clock_out ?? ""} options={outputs} title="Send MIDI clock and transport to an output (the studio as master)" onChange={(p) => call(() => api.io.setClockOut(p || null))} />
        </div>
        <span className="io-label">MIDI Time Code</span>
        <div className="io-inline">
          <Select<string>
            value={io.clock_out_mtc ?? ""}
            options={MTC_OPTIONS}
            disabled={!io.clock_out}
            width={110}
            title={io.clock_out ? "Send MIDI Time Code with the clock, at this frame rate, while the transport plays" : "Pick a clock output first: the timecode goes out with the clock"}
            onChange={(r) => call(() => api.io.setMtcOut(r || null))}
          />
        </div>
      </div>
    </section>
  );
}
