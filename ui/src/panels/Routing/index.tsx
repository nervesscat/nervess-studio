import { useRef, useState } from "react";
import type { Id, Track } from "../../api/types";
import { useStudio } from "../../store";
import { fromNorm, parseDb, toNorm } from "../../components/scale";
import { TypedValue } from "../../components/TypedValue";
import { useDragValue } from "../../components/useDragValue";
import { SEND_DEFAULT_DB, SEND_MAX_DB, SEND_MIN_DB, sendCommand } from "../Mixer/helpers";
import { type SendAsk, canOutputTo, canSend, columns, keyed, outputClick, outputOf, rows, sendClick } from "./matrix";
import { SidechainPicker } from "../DeviceRack/SidechainPicker";
import "./routing.css";

const db = (v: number) => (v <= -144 ? "-∞" : `${v > 0 ? "+" : ""}${v.toFixed(v === Math.round(v) ? 0 : 1)}`);

const WHERE = { min: SEND_MIN_DB, max: SEND_MAX_DB, default: SEND_DEFAULT_DB, unit: "db" as const };

/** One channel's send to one return: empty until clicked, then its level, set as on a mixer's send knob. */
function SendCell({ track, ret }: { track: Track; ret: Track }) {
  const run = useStudio((s) => s.run);
  const send = track.sends?.find((x) => x.target === ret.id);
  const pre = send?.pre_fader ?? false;
  const ok = canSend(track);
  const moved = useRef(false);
  const [typing, setTyping] = useState(false);
  const { shown, bind } = useDragValue({
    value: send?.level_db ?? SEND_MIN_DB,
    toNorm: (v) => toNorm(v, WHERE),
    fromNorm: (n) => fromNorm(n, WHERE),
    defaultValue: SEND_DEFAULT_DB,
    disabled: !send,
    onChange: () => (moved.current = true),
    onCommit: (db) => {
      if (db !== send?.level_db) void run(sendCommand(track.id, ret.id, db, pre));
    },
  });
  const ask = (what: SendAsk) => {
    const cmd = sendClick(track, ret.id, what);
    if (cmd) void run(cmd);
  };
  if (!ok) return <td className="rt-cell rt-send is-off" />;
  return (
    <td
      {...bind}
      className={`rt-cell rt-send${send ? " is-on" : ""}${pre ? " is-pre" : ""}`}
      role={send ? "slider" : "button"}
      tabIndex={0}
      aria-label={`${track.name} send to ${ret.name}`}
      aria-valuenow={send ? shown : undefined}
      aria-valuetext={send ? `${db(shown)} dB, ${pre ? "pre" : "post"}-fader` : undefined}
      title={
        send
          ? `${track.name} to ${ret.name}: ${db(shown)} dB, ${pre ? "pre" : "post"}-fader (drag, wheel or arrow keys: level, Ctrl-click or Enter: type it, Shift-click: ${pre ? "post" : "pre"}-fader, Alt-click or Delete: remove)`
          : `Add a send from ${track.name} to ${ret.name}`
      }
      onPointerDown={(e) => {
        if (typing) return;
        if (send && (e.ctrlKey || e.metaKey)) {
          e.preventDefault();
          setTyping(true);
          return;
        }
        moved.current = false;
        bind.onPointerDown(e);
        e.currentTarget.focus();
      }}
      onDoubleClick={() => !typing && bind.onDoubleClick()}
      onClick={(e) => {
        if (!moved.current && !typing && !e.ctrlKey && !e.metaKey) ask(e.altKey ? "remove" : e.shiftKey ? "flip" : "add");
      }}
      onKeyDown={(e) => {
        if (send && e.key === "Enter" && !e.shiftKey) {
          e.preventDefault();
          e.stopPropagation();
          setTyping(true);
          return;
        }
        const what = e.key === "Delete" || e.key === "Backspace" ? "remove" : e.key === "Enter" || e.key === " " ? (e.shiftKey ? "flip" : "add") : null;
        if (!what) return send ? bind.onKeyDown(e) : undefined;
        e.preventDefault();
        e.stopPropagation();
        ask(what);
      }}
    >
      {typing ? (
        <TypedValue
          className="w-knob-input"
          label={`${track.name} send to ${ret.name}`}
          text={db(shown)}
          onDone={(typed) => {
            const v = typed === null ? null : parseDb(typed);
            if (v !== null) void run(sendCommand(track.id, ret.id, v, pre));
            setTyping(false);
          }}
        />
      ) : send ? (
        <>
          {db(shown)}
          {pre && <sup>pre</sup>}
        </>
      ) : (
        "·"
      )}
    </td>
  );
}

/**
 * The routing matrix: one row per channel (indented inside its groups), one column per place a
 * signal can go. Output columns (Master and every group) take one dot per row: click to route
 * the channel there. Send columns (every return) show the send level: click to add a send,
 * drag or Ctrl-click to set it, Shift-click to switch it between pre- and post-fader, Alt-click to remove it. Feedback routes are rejected by
 * the studio and show as an error.
 */
export function Routing() {
  const project = useStudio((s) => s.project);
  const run = useStudio((s) => s.run);
  const devices = useStudio((s) => s.devices);
  if (!project) return <div className="rt-empty">No project</div>;
  const cols = columns(project);
  const list = rows(project);
  const output = (t: Track, g: Id | null) => {
    const cmd = outputClick(project, t, g);
    if (cmd) void run(cmd);
  };
  const pickers = (track: Id | null) => keyed(project, track, devices).map((d) => <SidechainPicker key={d.id} device={d} label={d.name} />);
  return (
    <div className="routing" tabIndex={0}>
      <table className="rt-table">
        <thead>
          <tr>
            <th className="rt-corner" rowSpan={2}>
              Channel
            </th>
            <th className="rt-group-head" colSpan={1 + cols.groups.length}>
              Output
            </th>
            {cols.returns.length > 0 && (
              <th className="rt-group-head" colSpan={cols.returns.length}>
                Sends
              </th>
            )}
            <th className="rt-corner" rowSpan={2}>
              Sidechain in
            </th>
          </tr>
          <tr>
            <th className="rt-col" title="The master bus">
              Master
            </th>
            {cols.groups.map((g) => (
              <th key={g.id} className="rt-col" title={`Group ${g.name}`}>
                <span className="rt-swatch" style={{ background: g.color }} />
                {g.name}
              </th>
            ))}
            {cols.returns.map((r) => (
              <th key={r.id} className="rt-col" title={`Return ${r.name}`}>
                <span className="rt-swatch" style={{ background: r.color }} />
                {r.name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {list.map(({ track: t, depth }) => {
            const out = outputOf(t);
            return (
              <tr key={t.id} className={`rt-row is-${t.kind}`}>
                <th className="rt-name" style={{ paddingLeft: 6 + depth * 12 }} title={t.name}>
                  <span className="rt-swatch" style={{ background: t.color }} />
                  {t.kind === "group" ? "▾ " : ""}
                  {t.name}
                </th>
                {[null, ...cols.groups.map((g) => g.id)].map((g) => {
                  const ok = canOutputTo(project, t, g);
                  const on = out === g;
                  return (
                    <td
                      key={g ?? "master"}
                      className={`rt-cell rt-out${on ? " is-on" : ""}${ok ? "" : " is-off"}`}
                      aria-label={`${t.name} output to ${g === null ? "master" : cols.groups.find((x) => x.id === g)?.name}`}
                      aria-pressed={on}
                      role="button"
                      tabIndex={ok ? 0 : undefined}
                      title={ok && !on ? `Route ${t.name} to ${g === null ? "the master" : cols.groups.find((x) => x.id === g)?.name}` : undefined}
                      onClick={() => ok && output(t, g)}
                      onKeyDown={(e) => {
                        if (!ok || (e.key !== "Enter" && e.key !== " ")) return;
                        e.preventDefault();
                        e.stopPropagation();
                        output(t, g);
                      }}
                    >
                      {on ? "●" : ok ? "○" : ""}
                    </td>
                  );
                })}
                {cols.returns.map((r) => (
                  <SendCell key={r.id} track={t} ret={r} />
                ))}
                <td className="rt-keys">{pickers(t.id)}</td>
              </tr>
            );
          })}
          <tr className="rt-row is-master">
            <th className="rt-name">Master</th>
            <td colSpan={1 + cols.groups.length + cols.returns.length} />
            <td className="rt-keys">{pickers(null)}</td>
          </tr>
        </tbody>
      </table>
    </div>
  );
}
