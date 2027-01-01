import type { Id, Send } from "../../api/types";
import { Knob, Toggle } from "../../components";
import { formatValue } from "../../components/scale";
import { useStudio } from "../../store";
import { SEND_DEFAULT_DB, SEND_MAX_DB, SEND_MIN_DB, sendCommand } from "./helpers";

export interface SendsProps {
  track: Id;
  trackName: string;
  sends: readonly Send[];
  returns: readonly { id: Id; name: string }[];
}

/**
 * A strip's sends: one row per return or group track, a level knob and a pre/post switch. A target
 * with no send shows its name whole and its knob dimmed at the bottom; turning it up adds the send, turning it
 * all the way down (or Alt-clicking the row) removes it. Each change is one command.
 */
export function Sends({ track, trackName, sends, returns }: SendsProps) {
  const run = useStudio((s) => s.run);
  if (!returns.length) return null;
  return (
    <div className="mx-sends" role="group" aria-label={`${trackName} sends`}>
      {returns.map((r) => {
        const send = sends.find((s) => s.target === r.id);
        return (
          <div
            key={r.id}
            className={`mx-send${send ? "" : " is-off"}`}
            title={send ? `Send to ${r.name} (Alt-click: remove)` : `No send to ${r.name}: turn the knob up to add one`}
            onClick={(e) => {
              if (e.altKey && send) void run({ type: "remove_send", track, target: r.id });
            }}
          >
            <span className="mx-send-name">{send ? r.name.replace(/^Return (?=\S)/, "") : r.name}</span>
            <Knob
              value={send?.level_db ?? SEND_MIN_DB}
              min={SEND_MIN_DB}
              max={SEND_MAX_DB}
              default={SEND_DEFAULT_DB}
              unit="db"
              size={18}
              bipolar={false}
              format={(db) => (db <= SEND_MIN_DB ? "Off" : formatValue(db, "db"))}
              ariaLabel={`${trackName} send to ${r.name}`}
              onCommit={(db) => void run(sendCommand(track, r.id, db, send?.pre_fader ?? false))}
            />
            {send && (
              <Toggle
                on={send.pre_fader}
                label="pre"
                title={send.pre_fader ? "Pre-fader: the send ignores this track's fader and pan" : "Post-fader: the send follows this track's fader and pan"}
                onChange={(pre) => void run({ type: "set_send", track, target: r.id, level_db: send.level_db, pre_fader: pre })}
              />
            )}
          </div>
        );
      })}
    </div>
  );
}
