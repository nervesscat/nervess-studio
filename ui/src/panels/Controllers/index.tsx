import { useCallback, useEffect, useRef, useState } from "react";
import { api, midiIn } from "../../api/client";
import type { ControllersStatus, ControllerStatus, IoStatus, MidiPort, ProfileSummary, SurfaceView } from "../../api/types";
import { onFrame, Select, Toggle } from "../../components";
import { useStudio } from "../../store";
import { describeMidiIn } from "../Input";
import { buttonNames, controlCounts, knobsTitle, recentFor, scriptChoice, scriptLabel, scriptOptions, scriptValue } from "./model";
import "./controllers.css";

const st = useStudio.getState;

/** While shown, how often to re-read what the controllers control (knob positions move). */
const POLL_MS = 1000;
/** After controller activity, re-read at most this often. */
const ACTIVITY_MS = 150;
/** Messages shown in each controller's test log. */
const LOG_ROWS = 10;

/**
 * The Controllers tab: the MIDI ports (connect), and for each connected controller its script
 * (auto-detected, picked by hand, or none), what the script maps, and a test view: the last
 * messages from that port and what its knobs and faders control now.
 */
export function ControllersPanel() {
  const io = useStudio((s) => s.io);
  const ioAvailable = useStudio((s) => s.ioAvailable);
  const shown = useStudio((s) => s.ui.bottomOpen && s.ui.bottomTab === "controllers");
  const project = useStudio((s) => s.project);
  const [status, setStatus] = useState<ControllersStatus | null>(null);
  const [missing, setMissing] = useState(false);
  const busy = useRef(false);
  const lastLoad = useRef(0);

  const load = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    lastLoad.current = performance.now();
    try {
      setStatus(await api.io.controllers());
      setMissing(false);
    } catch {
      setMissing(true);
    } finally {
      busy.current = false;
    }
  }, []);

  const connected = io?.midi_inputs.filter((p) => p.connected).map((p) => p.id).join("\n") ?? "";
  useEffect(() => {
    if (shown && ioAvailable) void load();
  }, [shown, ioAvailable, connected, project, load]);

  useEffect(() => {
    if (!shown || !ioAvailable) return;
    const timer = setInterval(() => void load(), POLL_MS);
    let seen = midiIn.at;
    const stop = onFrame((now) => {
      if (midiIn.at !== seen && now - lastLoad.current > ACTIVITY_MS) {
        seen = midiIn.at;
        void load();
      }
    });
    return () => {
      clearInterval(timer);
      stop();
    };
  }, [shown, ioAvailable, load]);

  const assign = async (port: string, value: string) => {
    try {
      setStatus(await api.io.assignController(port, scriptChoice(value)));
      st().setError(null);
    } catch (e) {
      st().setError(`Controller script: ${e instanceof Error ? e.message : e}`);
    }
  };

  return (
    <div className="panel ctl" data-testid="controllers-panel">
      {ioAvailable === false && <div className="io-note">This studio has no live input (an older server): hardware controllers are unavailable.</div>}
      {io && !io.hardware && <div className="io-note">Built without hardware input support: no MIDI ports to connect.</div>}
      {missing && ioAvailable && <div className="io-note">This studio has no controller scripts (an older server): connected ports work as plain MIDI and MIDI learn.</div>}
      <div className="io-cols">
        {io && <Ports io={io} status={status} />}
        <div className="ctl-cards">
          {io && status && status.controllers.length === 0 && <div className="io-empty">Connect a MIDI input to pick its script and test it.</div>}
          {status?.controllers.map((c) => (
            <ControllerCard key={c.port} c={c} scripts={status.scripts} port={io?.midi_inputs.find((p) => p.id === c.port)} onAssign={(v) => void assign(c.port, v)} />
          ))}
        </div>
      </div>
    </div>
  );
}

export function Ports({ io, status }: { io: IoStatus; status: ControllersStatus | null }) {
  const call = (f: () => Promise<IoStatus>) => void st().ioCall(f);
  return (
    <section className="io-col">
      <div className="io-head">
        <span>MIDI ports</span>
        <span className="tabbar-fill" />
        <button className="io-btn" title="List the MIDI ports again" onClick={() => call(api.io.rescanMidi)}>
          Rescan
        </button>
      </div>
      <div className="io-list">
        {io.midi_inputs.length === 0 && <div className="io-empty">No MIDI inputs found.</div>}
        {io.midi_inputs.map((p) => {
          const c = status?.controllers.find((c) => c.port === p.id);
          const script = c?.script ? status?.scripts.find((s) => s.id === c.script) : undefined;
          return (
            <div key={p.id} className="io-row" data-testid="ctl-port">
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
              {c && <span className="io-dim">{script ? script.name : "MIDI"}</span>}
            </div>
          );
        })}
      </div>
    </section>
  );
}

export function ControllerCard({ c, scripts, port, onAssign }: { c: ControllerStatus; scripts: ProfileSummary[]; port?: MidiPort; onAssign: (value: string) => void }) {
  const script = c.script ? scripts.find((s) => s.id === c.script) : undefined;
  return (
    <section className="ctl-card" data-testid="ctl-card">
      <div className="io-head">
        <span title={c.port}>{port?.name ?? c.port}</span>
        <span className="tabbar-fill" />
        <Select<string> value={scriptValue(c)} options={scriptOptions(scripts, c)} width={220} label="Controller script" title="The script that maps this controller's knobs, faders, pads and buttons" onChange={onAssign} />
      </div>
      <div className="ctl-body">
        <div className="ctl-info">
          {script ? (
            <>
              <div className="ctl-line">
                <span className="ctl-script">{scriptLabel(script)}</span>
                <span className="ctl-proto">{script.protocol}</span>
                <span className="io-dim">{c.assigned ? "picked" : "detected"}</span>
              </div>
              <div className="ctl-counts">{controlCounts(script)}</div>
              {script.buttons.length > 0 && <div className="ctl-buttons" title="Buttons the script maps">{buttonNames(script)}</div>}
              {script.notes && <div className="ctl-notes">{script.notes}</div>}
            </>
          ) : (
            <div className="ctl-notes">No script: the controller plays notes and its CCs work through MIDI learn.</div>
          )}
        </div>
        <TestLog port={c.port} />
        {c.view && <Controls view={c.view} />}
      </div>
    </section>
  );
}

/** The last messages from one port, re-drawn when new ones arrive. */
function TestLog({ port }: { port: string }) {
  const [, redraw] = useState(0);
  useEffect(() => {
    let seen = midiIn.at;
    return onFrame(() => {
      if (midiIn.at !== seen) {
        seen = midiIn.at;
        redraw((n) => n + 1);
      }
    });
  }, []);
  const rows = recentFor(midiIn.recent, port, LOG_ROWS);
  const now = performance.now();
  return (
    <div className="ctl-log" data-testid="ctl-log">
      <div className="ctl-sub">Test: move a control</div>
      {rows.length === 0 && <div className="io-empty">No messages yet.</div>}
      {rows.map((e, i) => (
        <div key={`${e.at}-${i}`} className={`ctl-msg${i === 0 && now - e.at < 300 ? " is-new" : ""}`}>
          {describeMidiIn(e)}
        </div>
      ))}
    </div>
  );
}

/** What the knobs and faders control now. */
function Controls({ view }: { view: SurfaceView }) {
  return (
    <div className="ctl-controls">
      <div className="ctl-sub">Knobs · {knobsTitle(view)}</div>
      <div className="ctl-knobs">
        {view.knobs.map((k) => (
          <div key={k.index} className="ctl-knob" title={`Knob ${k.index + 1}: ${k.label} (${Math.round(k.position * 100)}%)`}>
            <span className="ctl-knob-n">{k.index + 1}</span>
            <span className="ctl-knob-label">{k.label}</span>
            <span className="ctl-bar">
              <span style={{ width: `${Math.max(0, Math.min(1, k.position)) * 100}%` }} />
            </span>
          </div>
        ))}
        {view.knobs.length === 0 && <div className="io-empty">No knobs mapped.</div>}
      </div>
      {view.faders.length > 0 && (
        <>
          <div className="ctl-sub">Faders</div>
          <div className="ctl-faders">
            {view.faders.map((name, i) => (
              <span key={i} className="ctl-fader" title={`Fader ${i + 1}: ${name}`}>
                {name}
              </span>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
