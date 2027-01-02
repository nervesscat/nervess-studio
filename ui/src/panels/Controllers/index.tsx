import { useCallback, useEffect, useRef, useState } from "react";
import { api, controllersPush, isMissing, midiIn } from "../../api/client";
import type { ControllersStatus, ControllerStatus, IoStatus, MidiPort, ProfileSummary, SurfaceView, VelocityCurve } from "../../api/types";
import { onFrame, Select, Toggle } from "../../components";
import { EmptyState } from "../../components/EmptyState";
import { useStudio } from "../../store";
import { describeMidiIn } from "../Input";
import {
  buttonNames, clampVelocity, controlCounts, curveOf, curveOptions, curvePick, FIXED_DEFAULT, knobsTitle, parseScript, recentFor, SCRIPT_CURVE,
  scriptChoice, scriptLabel, scriptOptions, scriptText, scriptValue, type CurvePick,
} from "./model";
import "./controllers.css";
import { Loading } from "../../components/Loading";

const st = useStudio.getState;

/**
 * While shown, re-read the status this often when the socket has pushed none for as long (the
 * studio pushes it on changes and while controllers move things; older studios never do).
 */
const POLL_MS = 5000;
/** After controller activity with no socket pushes (an older studio), re-read at most this often. */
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
  const unread = useStudio((s) => (s.io ? null : s.ioError));
  const shown = useStudio((s) => s.ui.bottomOpen && s.ui.bottomTab === "controllers");
  const project = useStudio((s) => s.project);
  const [status, setStatus] = useState<ControllersStatus | null>(null);
  const [missing, setMissing] = useState(false);
  /** Ports given a velocity curve of their own here (the status only says the curve in effect). */
  const [ownCurve, setOwnCurve] = useState<ReadonlySet<string>>(new Set());
  const busy = useRef(false);
  const lastLoad = useRef(0);

  const load = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    lastLoad.current = performance.now();
    try {
      setStatus(await api.io.controllers());
      setMissing(false);
    } catch (e) {
      setMissing(isMissing(e));
    } finally {
      busy.current = false;
    }
  }, []);

  const online = useStudio((s) => s.connected);
  const connected = io?.midi_inputs.filter((p) => p.connected).map((p) => p.id).join("\n") ?? "";
  useEffect(() => {
    if (shown && ioAvailable) void load();
  }, [shown, ioAvailable, connected, project, load]);

  useEffect(() => {
    if (!shown || !ioAvailable) return;
    const timer = setInterval(() => {
      if (performance.now() - Math.max(controllersPush.at, lastLoad.current) >= POLL_MS) void load();
    }, POLL_MS);
    let seen = midiIn.at;
    let pushed = controllersPush.at;
    const stop = onFrame((now) => {
      if (controllersPush.at !== pushed) {
        pushed = controllersPush.at;
        if (controllersPush.latest) setStatus(controllersPush.latest);
        setMissing(false);
      }
      if (controllersPush.at === 0 && midiIn.at !== seen) {
        // A message inside the cool-down waits for it to end; any other tick settles, and every
        // socket message wakes the loop.
        if (now - lastLoad.current <= ACTIVITY_MS) return undefined;
        seen = midiIn.at;
        void load();
      }
      return false;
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

  const setVelocity = async (port: string, curve: VelocityCurve | null) => {
    try {
      setStatus(await api.io.setVelocity(port, curve));
      setOwnCurve((s) => {
        const next = new Set(s);
        if (curve === null) next.delete(port);
        else next.add(port);
        return next;
      });
      st().setError(null);
    } catch (e) {
      st().setError(`Velocity curve: ${e instanceof Error ? e.message : e}`);
    }
  };

  return (
    <div className="panel ctl" data-testid="controllers-panel">
      {ioAvailable === false && <div className="io-note">This studio has no live input (an older server): hardware controllers are unavailable.</div>}
      {!io && !unread && ioAvailable === null && <Loading className="io-empty" />}
      {unread && <div className="io-note" role="status">Could not read the inputs, trying again: {unread}</div>}
      {io && !io.hardware && <div className="io-note">Built without hardware input support: no MIDI ports to connect.</div>}
      {missing && ioAvailable && online && <div className="io-note">This studio has no controller scripts (an older server): connected ports work as plain MIDI and MIDI learn.</div>}
      <div className="io-cols">
        {io && <Ports io={io} status={status} />}
        <div className="ctl-cards">
          {io && status && status.controllers.length === 0 && (
            <EmptyState title="No controller connected" hint="Connect one on the left to choose what its knobs, pads and buttons do here, and to test them." />
          )}
          {status?.controllers.map((c) => (
            <ControllerCard
              key={c.port}
              c={c} scripts={status.scripts} port={io?.midi_inputs.find((p) => p.id === c.port)} onAssign={(v) => void assign(c.port, v)}
              ownCurve={ownCurve.has(c.port)}
              onVelocity={(curve) => void setVelocity(c.port, curve)}
              onSaved={setStatus}
            />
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
        <span>MIDI inputs</span>
        <span className="tabbar-fill" />
        <button className="io-btn" title="List the MIDI ports again" onClick={() => call(api.io.rescanMidi)}>
          Rescan
        </button>
      </div>
      <div className="io-list">
        {io.midi_inputs.length === 0 && <div className="io-empty">No MIDI keyboard or controller found. Plug one in, then press Rescan.</div>}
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

export interface ControllerCardProps {
  c: ControllerStatus;
  scripts: ProfileSummary[];
  port?: MidiPort;
  onAssign: (value: string) => void;
  /** The port has a velocity curve of its own (else it follows its script's). */
  ownCurve?: boolean;
  onVelocity?: (curve: VelocityCurve | null) => void;
  /** A script was saved: the status the studio replied with. */
  onSaved?: (status: ControllersStatus) => void;
}

export function ControllerCard({ c, scripts, port, onAssign, ownCurve = false, onVelocity, onSaved }: ControllerCardProps) {
  const script = c.script ? scripts.find((s) => s.id === c.script) : undefined;
  const [editing, setEditing] = useState(false);
  return (
    <section className="ctl-card" data-testid="ctl-card">
      <div className="io-head">
        <span title={c.port}>{port?.name ?? c.port}</span>
        <span className="tabbar-fill" />
        {c.velocity !== undefined && <VelocityPicker curve={c.velocity} own={ownCurve} onChange={(curve) => onVelocity?.(curve)} />}
        {script && (
          <button className="io-btn" title="Open this script's JSON to change it and save it as your own" onClick={() => setEditing((e) => !e)}>
            Edit script
          </button>
        )}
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
      {editing && script && <ScriptEditor id={script.id} onClose={() => setEditing(false)} onSaved={(s) => onSaved?.(s)} />}
    </section>
  );
}

/** A controller's velocity curve: its script's, or one of its own (a fixed one with its velocity). */
export function VelocityPicker({ curve, own, onChange }: { curve: VelocityCurve; own: boolean; onChange: (curve: VelocityCurve | null) => void }) {
  const pick: CurvePick = own ? curvePick(curve) : SCRIPT_CURVE;
  const fixed = typeof curve === "object" ? curve.fixed : FIXED_DEFAULT;
  const [draft, setDraft] = useState(String(fixed));
  useEffect(() => setDraft(String(fixed)), [fixed]);
  const commit = () => {
    const v = clampVelocity(Number(draft));
    setDraft(String(v));
    if (v !== fixed || pick !== "fixed") onChange(curveOf("fixed", v));
  };
  return (
    <span className="ctl-vel">
      <Select<CurvePick> value={pick} options={curveOptions(curve)} width={150} label="Velocity curve" title="How hard a key or pad must be hit for how loud a note" onChange={(p) => onChange(curveOf(p, fixed))} />
      {pick === "fixed" && (
        <input
          className="ctl-vel-n"
          type="number"
          min={1}
          max={127}
          value={draft}
          aria-label="Fixed velocity"
          title="Every note at this velocity (1-127)"
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") commit();
          }}
        />
      )}
    </span>
  );
}

/** A script's JSON to edit and save as a user script (a new id keeps the original as it is). */
function ScriptEditor({ id, onClose, onSaved }: { id: string; onClose: () => void; onSaved: (s: ControllersStatus) => void }) {
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    let live = true;
    api.io.script(id).then(
      (p) => live && setText(scriptText(p)),
      (e) => live && setError(`Could not read the script: ${e instanceof Error ? e.message : e}`),
    );
    return () => {
      live = false;
    };
  }, [id]);
  const save = async () => {
    if (text === null) return;
    const parsed = parseScript(text);
    if ("error" in parsed) return setError(parsed.error);
    setSaving(true);
    try {
      onSaved(await api.io.saveScript(parsed.script));
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  };
  return <ScriptEditorView text={text} error={error} saving={saving} onChange={(t) => (setText(t), setError(null))} onSave={() => void save()} onCancel={onClose} />;
}

export function ScriptEditorView({ text, error, saving, onChange, onSave, onCancel }: {
  text: string | null;
  error: string | null;
  saving: boolean;
  onChange: (text: string) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  return (
    <div className="ctl-edit" data-testid="ctl-edit">
      <div className="ctl-sub">Script JSON · change the id and name to save it as your own</div>
      {text === null && !error && <div className="io-empty">Loading…</div>}
      {text !== null && (
        <textarea className="ctl-edit-text" spellCheck={false} value={text} rows={14} aria-label="Script JSON" onChange={(e) => onChange(e.target.value)} onKeyDown={(e) => e.stopPropagation()} />
      )}
      {error && <div className="ctl-edit-error" role="alert">{error}</div>}
      <div className="ctl-edit-actions">
        <button className="io-btn" disabled={text === null || saving} title="Check and save the script; a saved script with this id is replaced" onClick={onSave}>
          {saving ? "Saving…" : "Save script"}
        </button>
        <button className="io-btn" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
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
      // Only a MIDI message changes it, and every one wakes the loop.
      return false;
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
