import type { Id, Track } from "../../api/types";
import { useStudio } from "../../store";
import { canOutputTo, canSend, columns, keysInto, outputClick, outputOf, rows, sendClick } from "./matrix";
import "./routing.css";

const db = (v: number) => (v <= -144 ? "-∞" : `${v > 0 ? "+" : ""}${v.toFixed(v === Math.round(v) ? 0 : 1)}`);

/**
 * The routing matrix: one row per channel (indented inside its groups), one column per place a
 * signal can go. Output columns (Master and every group) take one dot per row: click to route
 * the channel there. Send columns (every return) show the send level: click to add or remove a
 * send, Shift-click to switch it between pre- and post-fader. Feedback routes are rejected by
 * the studio and show as an error.
 */
export function Routing() {
  const project = useStudio((s) => s.project);
  const run = useStudio((s) => s.run);
  if (!project) return <div className="rt-empty">No project</div>;
  const cols = columns(project);
  const list = rows(project);
  const output = (t: Track, g: Id | null) => {
    const cmd = outputClick(project, t, g);
    if (cmd) void run(cmd);
  };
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
            const keys = keysInto(project, t.id);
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
                      onClick={() => ok && output(t, g)}
                    >
                      {on ? "●" : ok ? "○" : ""}
                    </td>
                  );
                })}
                {cols.returns.map((r) => {
                  const s = t.sends?.find((x) => x.target === r.id);
                  const ok = canSend(t);
                  return (
                    <td
                      key={r.id}
                      className={`rt-cell rt-send${s ? " is-on" : ""}${s?.pre_fader ? " is-pre" : ""}${ok ? "" : " is-off"}`}
                      role="button"
                      aria-label={`${t.name} send to ${r.name}`}
                      aria-pressed={!!s}
                      title={s ? `${db(s.level_db)} dB ${s.pre_fader ? "pre" : "post"}-fader (click: remove, Shift-click: ${s.pre_fader ? "post" : "pre"}-fader)` : ok ? "Add a send" : ""}
                      onClick={(e) => {
                        const cmd = sendClick(t, r.id, e.shiftKey);
                        if (cmd) void run(cmd);
                      }}
                    >
                      {s ? (
                        <>
                          {db(s.level_db)}
                          {s.pre_fader && <sup>pre</sup>}
                        </>
                      ) : ok ? (
                        "·"
                      ) : (
                        ""
                      )}
                    </td>
                  );
                })}
                <td className="rt-keys" title={keys.join("\n")}>
                  {keys.join(", ")}
                </td>
              </tr>
            );
          })}
          <tr className="rt-row is-master">
            <th className="rt-name">Master</th>
            <td colSpan={1 + cols.groups.length + cols.returns.length} />
            <td className="rt-keys">{keysInto(project, null).join(", ")}</td>
          </tr>
        </tbody>
      </table>
    </div>
  );
}
