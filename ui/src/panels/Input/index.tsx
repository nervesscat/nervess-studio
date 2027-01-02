import { useEffect, useRef } from "react";
import { api, midiIn } from "../../api/client";
import type { IoStatus, MidiInEvent, MonitorMode } from "../../api/types";
import { Meter, NumberDrag, onFrame, Segmented, Select, Toggle } from "../../components";
import { describeCc, describeTarget, removeMapping } from "../../lib/io";
import { useStudio } from "../../store";
import { StepInputPanel } from "./StepInput";
import { latencyText } from "./latency";
import { MidiSync, RouteControls } from "./MidiSync";
import "./input.css";
import { Loading } from "../../components/Loading";

const st = useStudio.getState;
const call = (f: () => Promise<IoStatus>) => void st().ioCall(f);

export const MONITOR_MODES: MonitorMode[] = ["off", "auto", "on"];

const ms = (v: number) => `${Math.round(v * 10) / 10} ms`;

/** How long the activity light stays lit after a controller message. */
const LED_MS = 150;

/** The input level: read every frame from the latest status (no re-render). */
const inputLevel = (): [number, number] | number => {
  const io = st().io;
  if (!io) return 0;
  return io.audio_input?.stereo === false ? io.input_peak[0] : io.input_peak;
};

export function describeMidiIn(e: MidiInEvent): string {
  const ch = `ch ${e.channel + 1}`;
  if (e.kind === "cc") return `CC ${e.number} = ${e.value} · ${ch}`;
  return `${e.kind === "note_on" ? "Note on" : "Note off"} ${e.number} · ${ch}`;
}

/**
 * The Input tab: MIDI controllers (connect, rescan, activity), the audio recording input
 * (device, channels, monitoring, level), and the MIDI mappings made by MIDI learn.
 */
export function InputPanel() {
  const io = useStudio((s) => s.io);
  const available = useStudio((s) => s.ioAvailable);
  const unread = useStudio((s) => (s.io ? null : s.ioError));
  return (
    <div className="panel io" data-testid="input-panel">
      {available === false && (
        <div className="io-note">This studio has no live input (an older server): recording, MIDI controllers and audio input are unavailable. Mappings saved in the project are listed below.</div>
      )}
      {!io && !unread && available === null && <Loading className="io-empty" />}
      {unread && <div className="io-note" role="status">Could not read the inputs, trying again: {unread}</div>}
      {io && !io.hardware && (
        <div className="io-note">Built without hardware input support: the computer keyboard (⌨ in the transport bar) still plays and records.</div>
      )}
      <div className="io-cols">
        {io && <MidiInputs io={io} />}
        {io && <MidiSync io={io} />}
        {io && <AudioInput io={io} />}
        {io && <StepInputPanel io={io} />}
        <Mappings />
      </div>
    </div>
  );
}

function ActivityLed() {
  const led = useRef<HTMLSpanElement>(null);
  const text = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    let shown: MidiInEvent | null = null;
    return onFrame((now) => {
      const lit = midiIn.latest !== null && now - midiIn.at < LED_MS;
      led.current?.classList.toggle("is-lit", lit);
      if (midiIn.latest !== shown && text.current) {
        shown = midiIn.latest;
        text.current.textContent = shown ? describeMidiIn(shown) : "";
      }
      return lit ? undefined : false;
    });
  }, []);
  return (
    <>
      <span ref={led} className="io-led" title="MIDI activity" />
      <span ref={text} className="io-last" />
    </>
  );
}

function MidiInputs({ io }: { io: IoStatus }) {
  return (
    <section className="io-col">
      <div className="io-head">
        <span>MIDI inputs</span>
        <ActivityLed />
        <span className="tabbar-fill" />
        <button className="io-btn" title="List the MIDI ports again" onClick={() => call(api.io.rescanMidi)}>
          Rescan
        </button>
      </div>
      <div className="io-list">
        {io.midi_inputs.length === 0 && (
          <div className="io-empty">
            No MIDI keyboard or controller found. Plug one in, then press Rescan. Without one, the computer keys play notes: ⌨ in the transport bar.
          </div>
        )}
        {io.midi_inputs.map((p) => (
          <div key={p.id} className="io-row" data-testid="midi-port">
            <Toggle
              on={p.connected}
              label={p.connected ? "On" : "Off"}
              wide
              color="var(--ok)"
              title={p.connected ? "Connected: click to disconnect" : "Click to connect"}
              onChange={(on) => call(() => (on ? api.io.connectMidi(p.id) : api.io.disconnectMidi(p.id)))}
            />
            <span className="io-name" title={p.id}>
              {p.name}
            </span>
            {p.connected && <RouteControls port={p} />}
          </div>
        ))}
      </div>
    </section>
  );
}

function AudioInput({ io }: { io: IoStatus }) {
  const choice = io.audio_input;
  const dev = io.audio_inputs.find((d) => d.id === choice?.device);
  const channels = dev?.channels ?? 2;
  const stereo = choice?.stereo ?? channels > 1;
  const width = stereo ? 2 : 1;
  const firsts = Array.from({ length: Math.max(1, Math.floor((channels - width) / width) + 1) }, (_, i) => i * width);
  const devOptions = [{ value: "", label: "None" }, ...io.audio_inputs.map((d) => ({ value: d.id, label: d.name }))];
  const set = (patch: { device?: string | null; first_channel?: number; stereo?: boolean }) =>
    call(() =>
      api.io.setAudioInput({
        device: patch.device !== undefined ? patch.device : (choice?.device ?? null),
        first_channel: patch.first_channel ?? choice?.first_channel ?? 0,
        stereo: patch.stereo ?? stereo,
      }),
    );
  const chLabel = (f: number) => (width === 2 ? `${f + 1}-${f + 2}` : String(f + 1));

  return (
    <section className="io-col">
      <div className="io-head">
        <span>Audio input</span>
      </div>
      <div className="io-grid">
        <span className="io-label">Device</span>
        <Select<string> value={choice?.device ?? ""} options={devOptions} onChange={(d) => set({ device: d || null, first_channel: 0 })} title="The input audio tracks record from" />
        {dev && (
          <>
            <span className="io-label">Channels</span>
            <div className="io-inline">
              <Segmented value={stereo ? 1 : 0} options={["Mono", "Stereo"]} disabled={channels < 2} onChange={(i) => set({ stereo: i === 1, first_channel: 0 })} />
              <Select<number>
                value={choice?.first_channel ?? 0}
                options={firsts.map((f) => ({ value: f, label: chLabel(f) }))}
                width={64}
                title="First input channel"
                onChange={(first_channel) => set({ first_channel })}
              />
              <span className="io-dim">
                {dev.channels} ch · {Math.round(dev.sample_rate / 100) / 10} kHz
              </span>
            </div>
          </>
        )}
        <span className="io-label">Monitor</span>
        <div className="io-inline">
          <span title="Hear the input: never, while an audio track is armed (not during plain playback), or always">
            <Segmented
              value={MONITOR_MODES.indexOf(io.settings.monitor ?? "off")}
              options={["Off", "Auto", "On"]}
              disabled={!choice}
              onChange={(i) => call(() => api.io.settings({ monitor: MONITOR_MODES[i] }))}
            />
          </span>
          <span className={`io-dim${io.monitoring ? " io-hearing" : ""}`} data-testid="hearing">
            {io.monitoring ? "hearing" : ""}
          </span>
          <Meter getLevel={inputLevel} height={36} width={12} title="Input level" />
        </div>
        <span className="io-label">Latency</span>
        <div className="io-inline io-wrap" title="Latency compensation: what was played along to the speakers lands this much earlier">
          <span className="io-pair">
            <span className="io-dim">Audio</span>
            <NumberDrag value={io.settings.audio_offset_ms ?? 0} min={0} max={1000} step={0.5} width={48} format={ms} title="Audio latency compensation (ms)" onCommit={(v) => call(() => api.io.settings({ audio_offset_ms: v }))} />
          </span>
          <span className="io-pair">
            <span className="io-dim">MIDI</span>
            <NumberDrag value={io.settings.midi_offset_ms ?? 0} min={0} max={1000} step={0.5} width={48} format={ms} title="MIDI latency compensation (ms)" onCommit={(v) => call(() => api.io.settings({ midi_offset_ms: v }))} />
          </span>
          <span className="io-dim" data-testid="latency-devices" title="What the devices report; recordings move earlier by the input plus the output (the offsets add to that)">
            {latencyText(io.latency)}
          </span>
        </div>
      </div>
    </section>
  );
}

function Mappings() {
  const project = useStudio((s) => s.project);
  const devices = useStudio((s) => s.devices);
  const learn = useStudio((s) => s.io?.learn ?? null);
  const mappings = project?.midi_mappings ?? [];
  return (
    <section className="io-col io-col-wide">
      <div className="io-head">
        <span>MIDI mappings</span>
        <span className="io-dim">{mappings.length || ""}</span>
      </div>
      {learn && (
        <div className="io-learning" data-testid="learning">
          <span>Move a control on your controller for {describeTarget(learn, project, devices)}…</span>
          <button className="io-btn" onClick={() => call(api.io.cancelLearn)}>
            Cancel
          </button>
        </div>
      )}
      <div className="io-list">
        {mappings.length === 0 && <div className="io-empty">No mappings yet. Right-click (or Alt-click) a knob or fader, then MIDI learn.</div>}
        {mappings.map((m) => (
          <div key={m.id} className="io-row" data-testid="midi-mapping">
            <span className="io-cc">{describeCc(m)}</span>
            <span className="io-name">{describeTarget(m.target, project, devices)}</span>
            {(m.min !== 0 || m.max !== 1) && (
              <span className="io-dim" title="The part of the range the controller sweeps">
                {Math.round(m.min * 100)}–{Math.round(m.max * 100)}%
              </span>
            )}
            <button className="icon-btn io-remove" title="Remove this mapping" onClick={() => removeMapping(m.id)}>
              ✕
            </button>
          </div>
        ))}
      </div>
    </section>
  );
}
