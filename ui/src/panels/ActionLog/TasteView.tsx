import { useEffect, useMemo, useRef, useState } from "react";
import { noteEvent } from "../../components";
import { useStudio } from "../../store";
import { keepTaste, keptTaste } from "./keptTaste";
import { FATES, editLine, fetchTaste, kindName, lately, percent, segments, topDevices, type Taste } from "./taste";

const DEVICE_FATES = ["kept", "removed", "undone"] as const;
const SENTIMENTS = [
  { value: "like", label: "+", title: "I like this" },
  { value: "dislike", label: "−", title: "I don't like this" },
] as const;

const fmt = (x: number, digits = 0) => (Number.isFinite(x) ? x.toFixed(digits) : "–");

/** A stacked bar: one segment per non-empty count, with its share in the tooltip. */
function Bar({ counts, order, label }: { counts: Partial<Record<string, number>>; order: readonly string[]; label: string }) {
  const segs = segments(counts, order);
  const text = segs.map((s) => `${s.key} ${s.n}`).join(", ");
  return (
    <span className="taste-bar" role="img" aria-label={`${label}: ${text || "nothing yet"}`} title={text}>
      {segs.map((s) => (
        <span key={s.key} className={`taste-seg is-${s.key}`} style={{ flexGrow: s.share }} />
      ))}
    </span>
  );
}

/**
 * The taste view: what the log says about the human. How each agent's edits fared (kept,
 * adjusted, reverted, undone), which devices stay in their projects and which get thrown out,
 * their habits (tempo, key, levels), and what they said, with a box to say more.
 */
export function TasteView({ line }: { line: (seq: number, commands: number) => string | null }) {
  const revision = useStudio((s) => s.project?.revision);
  const devices = useStudio((s) => s.devices);
  const projectTracks = useStudio((s) => s.project?.tracks);
  const [taste, setTaste] = useState<Taste | null>(() => keptTaste<Taste>("view"));
  const [failed, setFailed] = useState(false);
  const [text, setText] = useState("");
  const [sentiment, setSentiment] = useState<string | null>(null);
  const busy = useRef(false);

  // Read again when the studio is back after it was away.
  const connected = useStudio((s) => s.connected);
  const refresh = useRef(() => {});
  refresh.current = () => {
    if (busy.current) return;
    busy.current = true;
    fetchTaste()
      .then((t) => {
        keepTaste("view", t);
        setTaste(t);
        setFailed(false);
      })
      .catch(() => setFailed(true))
      .finally(() => {
        busy.current = false;
      });
  };
  // The profile replays the whole log: refresh a while after edits settle, not on every one.
  useEffect(() => {
    const t = setTimeout(() => refresh.current(), 600);
    return () => clearTimeout(t);
  }, [revision, connected]);

  const names = useMemo(() => new Map(devices.map((d) => [d.kind, d.name])), [devices]);
  const tracks = useMemo(() => new Map((projectTracks ?? []).map((t) => [t.id, `“${t.name}”`])), [projectTracks]);

  const say = () => {
    const t = text.trim();
    if (!t) return;
    noteEvent("feedback", sentiment ? { text: t, sentiment } : { text: t });
    setText("");
    setSentiment(null);
    setTimeout(() => refresh.current(), 300);
  };

  if (!taste) return <div className="taste muted">{failed ? "The taste profile is not reachable." : "Reading the log…"}</div>;
  const { profile: p, edits } = taste;
  const recent = [...edits].reverse().slice(0, 40);
  const devs = topDevices(p.devices);
  const topChain = p.mix.chains[0];

  return (
    <div className="taste" aria-label="Taste">
      <div className="taste-span">
        {p.span.entries} actions · {p.span.sessions} session{p.span.sessions === 1 ? "" : "s"} · you {p.span.human_actions} · agents {p.span.agent_actions}
      </div>

      <section className="taste-sec" aria-labelledby="taste-agents">
        <h3 id="taste-agents">Agents' edits</h3>
        {p.agents.length === 0 && <div className="muted">No agent edits yet.</div>}
        {p.agents.map((a) => (
          <div key={a.agent} className="taste-row">
            <span className="taste-name is-agent">{a.agent}</span>
            <Bar counts={a as unknown as Record<string, number>} order={FATES.map((f) => f.fate)} label={`${a.agent}'s edits`} />
            <span className="taste-num" title={`You kept ${percent(a.acceptance)} of ${a.steps} steps${a.recent_acceptance !== undefined ? `, ${percent(a.recent_acceptance)} lately` : ""}`}>
              {percent(a.acceptance)}
            </span>
          </div>
        ))}
        {p.agents.length > 0 && (
          <div className="taste-legend">
            {FATES.map((f) => (
              <span key={f.fate} title={f.title}>
                <i className={`taste-dot is-${f.fate}`} />
                {f.label}
              </span>
            ))}
          </div>
        )}
        {recent.length > 0 && (
          <ul className="taste-edits" aria-label="Recent agent edits">
            {recent.map((e) => (
              <li key={e.seq} className={`taste-edit is-${e.fate}`} title={`#${e.seq} by ${e.agent}${e.decided_by ? `, decided by #${e.decided_by}` : ""}`}>
                <span className={`taste-fate is-${e.fate}`}>{e.fate}</span>
                <span className="taste-edit-line" title={editLine(e, names, tracks, line(e.seq, e.commands))}>{editLine(e, names, tracks, line(e.seq, e.commands))}</span>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="taste-sec" aria-labelledby="taste-devices">
        <h3 id="taste-devices">Devices</h3>
        {devs.length === 0 && <div className="muted">No devices used yet.</div>}
        {devs.map((d) => {
          const preset = [...d.presets].sort((a, b) => b.kept - a.kept || b.loaded - a.loaded)[0];
          return (
            <div key={d.kind} className="taste-row" title={`${kindName(d.kind, names)}: added ${d.added} (you ${d.added_by_human}, agents ${d.added_by_agent})${preset ? `\nPreset: ${preset.name}, kept ${preset.kept}` : ""}`}>
              <span className="taste-name">{kindName(d.kind, names)}</span>
              <Bar counts={d as unknown as Record<string, number>} order={DEVICE_FATES} label={kindName(d.kind, names)} />
              <span className="taste-num" title={d.recent_kept_ratio !== undefined ? `${percent(d.recent_kept_ratio)} kept lately` : undefined}>
                {percent(d.kept_ratio)}
              </span>
            </div>
          );
        })}
      </section>

      <section className="taste-sec" aria-labelledby="taste-habits">
        <h3 id="taste-habits">Habits</h3>
        <dl className="taste-habits">
          {p.tempo && (
            <>
              <dt>Tempo</dt>
              <dd title={`Lately; all-time median ${fmt(p.tempo.median)} BPM over ${p.tempo.count} projects`}>
                {fmt(lately(p.tempo))} BPM <span className="muted">({fmt(p.tempo.min)}–{fmt(p.tempo.max)})</span>
              </dd>
            </>
          )}
          {p.notes.overall_key && (
            <>
              <dt>Key</dt>
              <dd>
                {p.notes.overall_key.name} <span className="muted">{percent(p.notes.overall_key.confidence)}</span>
              </dd>
            </>
          )}
          {p.notes.notes > 0 && (
            <>
              <dt>Notes</dt>
              <dd>
                {p.notes.lowest}–{p.notes.highest}
                {p.notes.velocity && <span className="muted"> · vel {fmt(p.notes.velocity.median, 2)}</span>}
              </dd>
            </>
          )}
          {p.mix.track_volume_db && (
            <>
              <dt>Levels</dt>
              <dd title={`Lately; all-time median ${fmt(p.mix.track_volume_db.median, 1)} dB`}>
                {fmt(lately(p.mix.track_volume_db), 1)} dB <span className="muted">· {percent(p.mix.panned_share)} panned</span>
              </dd>
            </>
          )}
          {topChain && (
            <>
              <dt>Chain</dt>
              <dd title={`${topChain.count} ${topChain.count === 1 ? "track" : "tracks"}`}>{topChain.name.split(/\s*[>,→]\s*/).map((k) => kindName(k, names)).join(" → ")}</dd>
            </>
          )}
        </dl>
        {!p.tempo && p.notes.notes === 0 && !p.mix.track_volume_db && <div className="muted">Habits show once a project has been worked on.</div>}
      </section>

      <section className="taste-sec" aria-labelledby="taste-said">
        <h3 id="taste-said">What you said</h3>
        <ul className="taste-said">
          {[...p.feedback].reverse().slice(0, 12).map((f) => (
            <li key={f.seq} className={f.sentiment ? `is-${f.sentiment}` : undefined}>
              {f.text}
              {f.about && <span className="muted"> · {kindName(f.about, names)}</span>}
            </li>
          ))}
        </ul>
        <div className="taste-say">
          {SENTIMENTS.map((s) => (
            <button
              key={s.value}
              type="button"
              className={`alog-kind${sentiment === s.value ? " is-on" : ""}`}
              title={s.title}
              aria-pressed={sentiment === s.value}
              onClick={() => setSentiment(sentiment === s.value ? null : s.value)}
            >
              {s.label}
            </button>
          ))}
          <input
            className="alog-search"
            placeholder="Tell agents what you like…"
            aria-label="Feedback for agents"
            value={text}
            maxLength={500}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") say();
              if (e.key === "Escape") setText("");
            }}
          />
        </div>
      </section>
    </div>
  );
}
