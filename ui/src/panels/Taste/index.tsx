import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { DeviceInfo } from "../../api/types";
import { formatValue } from "../../components/scale";
import { useStudio } from "../../store";
import {
  CONF_LABEL,
  EXPORT_URL,
  correct,
  deleteAll,
  explain,
  fetchBrief,
  genres,
  grouped,
  factParam, factText, keyLabel,
  pinFor,
  pinnable,
  type Change,
  type Explanation,
  withNames,
  type Fact,
  type ScopeChoice,
  type TasteBrief,
} from "./model";
import "./taste.css";
import { dropKeptTaste, keepTaste, keptTaste } from "../ActionLog/keptTaste";
import { askConfirm } from "../../overlays/questions";
import { stamp } from "../../lib/when";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * The Taste panel: what agents have learnt about the human, fact by fact, with the evidence
 * behind each, and the human's say over it. Pin a fact to a value of their own, forget one,
 * see why one holds, scope it all to this project or a genre, start learning afresh, export
 * or delete what was learnt. Nothing leaves this machine.
 */
export function Taste() {
  const revision = useStudio((s) => s.project?.revision);
  const projectName = useStudio((s) => s.project?.name ?? "");
  const devices = useStudio((s) => s.devices);
  const names = useMemo(() => new Map(devices.map((d) => [d.kind, d.name])), [devices]);
  const [choice, setScope] = useState<ScopeChoice>({ kind: "all" });
  // "This project" follows the open project.
  const scope = useMemo<ScopeChoice>(() => (choice.kind === "project" ? { kind: "project", project: projectName } : choice), [choice, projectName]);
  // Per scope: another choice never shows the facts of the one before.
  const scopeKey = JSON.stringify(scope);
  const [read, setRead] = useState<{ key: string; data: TasteBrief | null }>({ key: "", data: null });
  const data = read.key === scopeKey ? read.data : keptTaste<TasteBrief>(scopeKey);
  const [error, setError] = useState<string | null>(null);
  // Read again when the studio is back after it was away.
  const connected = useStudio((s) => s.connected);
  const [open, setOpen] = useState<{ key: string; why: Explanation | null } | null>(null);
  const [pinning, setPinning] = useState<Pinning | null>(null);
  const [genreText, setGenreText] = useState("");
  const seq = useRef(0);

  const load = useRef((_s: ScopeChoice) => {});
  load.current = (s: ScopeChoice) => {
    const n = ++seq.current;
    fetchBrief(s)
      .then((d) => {
        if (n !== seq.current) return;
        keepTaste(JSON.stringify(s), d);
        setRead({ key: JSON.stringify(s), data: d });
        setError(null);
      })
      .catch((e) => n === seq.current && setError(message(e)));
  };
  // The profile replays the log: refresh a while after edits settle, and when the scope changes.
  const first = useRef("");
  useEffect(() => {
    const now = first.current !== scopeKey;
    first.current = scopeKey;
    const t = setTimeout(() => load.current(scope), now ? 0 : 600);
    return () => clearTimeout(t);
  }, [revision, scope, scopeKey, connected]);

  const tagged = (data?.genres ?? data?.corrections.genres)?.[projectName] ?? "";
  useEffect(() => setGenreText(tagged), [tagged]);

  const why = (key: string) => {
    setOpen({ key, why: null });
    explain(key, scope)
      .then((w) => setOpen((o) => (o?.key === key ? { key, why: w } : o)))
      .catch((e) => setError(message(e)));
  };

  const toggleWhy = (key: string) => (open?.key === key ? setOpen(null) : why(key));

  // After a correction the list and an open explanation both say what holds now.
  const run = (change: Change) =>
    correct(change)
      .then(() => {
        load.current(scope);
        if (open) why(open.key);
      })
      .catch((e) => setError(message(e)));

  const savePin = () => {
    if (!pinning) return;
    const pin = pinFor(pinning.learnt, pinning.text, factParam(pinning.key, devices)?.param);
    if (pin === null) return;
    if ("error" in pin) return setPinning({ ...pinning, error: pin.error });
    const { value } = pin;
    const note = pinning.note.trim();
    void run({ action: "pin", key: pinning.key, value, ...(note ? { note } : {}) });
    setPinning(null);
  };

  const reset = async () => {
    if (await askConfirm("Start learning your taste afresh from now on?", "Reset", { hint: "Pins stay, and the log is kept." })) void run({ action: "reset" });
  };

  const wipe = async () => {
    try {
      const p = await deleteAll(false);
      const sure = await askConfirm("Delete everything learnt?", "Delete", { hint: `The whole action log (${p.entries ?? 0} entries), your pins, forgets and genre tags. This cannot be undone.`, danger: true });
      if (!sure) return;
      await deleteAll(true);
      dropKeptTaste();
      setRead({ key: "", data: null });
      load.current(scope);
    } catch (e) {
      setError(message(e));
    }
  };

  const allGenres = genres(data?.corrections, data?.genres);
  const scopeValue = scope.kind === "all" ? "all" : scope.kind === "project" ? "project" : `genre:${scope.genre}`;
  const groups = grouped(data?.brief.facts ?? []);
  const forgotten = data?.corrections.forgotten ?? [];

  return (
    <div className="tst" aria-label="Taste profile: what agents learnt">
      <div className="tst-bar">
        <label className="tst-field">
          <span>Learn from</span>
          <select
            value={scopeValue}
            aria-label="Learn from"
            onChange={(e) => {
              const v = e.target.value;
              setOpen(null);
              setScope(v === "all" ? { kind: "all" } : v === "project" ? { kind: "project", project: projectName } : { kind: "genre", genre: v.slice(6) });
            }}
          >
            <option value="all">Everything</option>
            <option value="project">This project</option>
            {allGenres.map((g) => (
              <option key={g} value={`genre:${g}`}>
                Genre: {g}
              </option>
            ))}
          </select>
        </label>
        <label className="tst-field" title="Tag this project with a genre, to see your taste in that genre">
          <span>Genre</span>
          <input
            className="tst-genre"
            value={genreText}
            placeholder="untagged"
            aria-label="This project's genre"
            maxLength={40}
            onChange={(e) => setGenreText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") (e.target as HTMLInputElement).blur();
              if (e.key === "Escape") setGenreText(tagged);
            }}
            onBlur={() => genreText.trim().toLowerCase() !== tagged && void run({ action: "tag_genre", genre: genreText })}
          />
        </label>
        <span className="tst-count">{data ? `${data.brief.facts.length} facts from ${data.brief.learnt_from} actions` : ""}</span>
        <span className="tst-spacer" />
        <button type="button" onClick={reset} title="Learn only from what you do from now on (pins stay)">
          Reset
        </button>
        <a className="tst-link" href={EXPORT_URL} download="taste_export.json" title="Download what was learnt, with your corrections, as JSON">
          Export
        </a>
        <button type="button" className="tst-danger" onClick={() => void wipe()} title="Delete the action log and everything learnt from it">
          Delete…
        </button>
      </div>
      {error && <div className="tst-error">{error}</div>}
      {data?.corrections.reset_at_ms && <div className="tst-note">Learning since {stamp(data.corrections.reset_at_ms)}.</div>}
      <div className="tst-list">
        {!data && !error && <div className="tst-empty">Reading the log…</div>}
        {data && groups.length === 0 && <div className="tst-empty">Nothing learnt yet: your taste shows here as you work, and agents read it before they make music for you.</div>}
        {groups.map((g) => (
          <section key={g.id} className="tst-group" aria-label={g.label}>
            <h3>{g.label}</h3>
            {g.facts.map((f) => (
              <FactRow
                key={f.key}
                fact={{ ...f, text: factText(f, names, devices) }}
                label={keyLabel(f.key, names, devices)}
                open={open?.key === f.key ? open.why && nameWhy(open.why, names, open.key, devices) : undefined}
                pinning={pinning?.key === f.key ? pinning : null}
                onWhy={() => toggleWhy(f.key)}
                onPin={() => setPinning({ key: f.key, learnt: f.value, text: pinText(f, devices), note: "" })}
                onPinEdit={(p) => setPinning(p)}
                onPinSave={savePin}
                onPinCancel={() => setPinning(null)}
                onForget={() => void run({ action: "forget", key: f.key })}
                onUnpin={() => void run({ action: "unset", key: f.key })}
              />
            ))}
          </section>
        ))}
        {forgotten.length > 0 && (
          <section className="tst-group" aria-label="Forgotten">
            <h3>Forgotten</h3>
            {forgotten.map((f) => (
              <div key={f.key} className="tst-row is-forgotten">
                <span className="tst-key">{keyLabel(f.key, names, devices)}</span>
                <span className="tst-text">left out of what agents read</span>
                <span className="tst-tools">
                  <button type="button" className="icon-btn" onClick={() => void run({ action: "unset", key: f.key })} title="Learn this again">
                    Restore
                  </button>
                </span>
              </div>
            ))}
          </section>
        )}
      </div>
    </div>
  );
}

/** What the pin field starts from: the learnt value, as its knob writes it. */
const pinText = (f: Fact, devices: readonly DeviceInfo[]) => {
  const of = factParam(f.key, devices);
  return of && typeof f.value === "number" ? formatValue(f.value, of.param.unit, of.param.choices) : String(f.value);
};

const nameWhy = (why: Explanation, names: ReadonlyMap<string, string>, key: string, devices: readonly DeviceInfo[]): Explanation => ({
  ...why,
  learnt: why.learnt && { ...why.learnt, text: factText({ key, text: why.learnt.text }, names, devices) },
  because: why.because.map((b) => withNames(b, names)),
});

/** A pin being typed: what the fact's learnt value is, and what was wrong with the last try. */
interface Pinning {
  key: string;
  learnt: unknown;
  text: string;
  note: string;
  error?: string;
}

interface FactRowProps {
  fact: Fact;
  label: string;
  open: Explanation | null | undefined;
  pinning: Pinning | null;
  onWhy: () => void;
  onPin: () => void;
  onPinEdit: (p: Pinning) => void;
  onPinSave: () => void;
  onPinCancel: () => void;
  onForget: () => void;
  onUnpin: () => void;
}

export function FactRow({ fact: f, label, open, pinning, onWhy, onPin, onPinEdit, onPinSave, onPinCancel, onForget, onUnpin }: FactRowProps) {
  const keys = (e: KeyboardEvent) => {
    if (e.key === "Enter") onPinSave();
    if (e.key === "Escape") onPinCancel();
  };
  return (
    <div className={`tst-fact${f.pinned ? " is-pinned" : ""}`}>
      <div className="tst-row">
        <button type="button" className="tst-key" onClick={onWhy} aria-expanded={open !== undefined} title={`${label}: show what this was learnt from`}>
          {label}
        </button>
        <span className="tst-text" title={f.text}>
          {f.text}
        </span>
        {f.pinned ? (
          <span className="tst-badge is-pin" title="Pinned by you: holds whatever the log says">
            pinned
          </span>
        ) : (
          <span className={`tst-badge is-${f.confidence}`} title={`${f.evidence} observations, ${f.confidence} confidence`}>
            {f.evidence} · {CONF_LABEL[f.confidence]}
          </span>
        )}
        <span className="tst-tools">
          {f.pinned ? (
            <button type="button" className="icon-btn" onClick={onUnpin} title="Unpin: go back to what was learnt">
              Unpin
            </button>
          ) : (
            pinnable(f.key) && (
              <button type="button" className="icon-btn" onClick={onPin} title="Pin a value of your own">
                Pin
              </button>
            )
          )}
          <button type="button" className="icon-btn" onClick={onForget} title="Forget: agents stop reading this">
            Forget
          </button>
        </span>
      </div>
      {pinning && (
        <div className="tst-pin">
          <input autoFocus onFocus={(e) => e.target.select()} aria-label={`Value for ${label}`} aria-invalid={!!pinning.error} value={pinning.text} onChange={(e) => onPinEdit({ ...pinning, text: e.target.value, error: undefined })} onKeyDown={keys} />
          <input aria-label="Why (optional)" placeholder="why (optional)" value={pinning.note} maxLength={200} onChange={(e) => onPinEdit({ ...pinning, note: e.target.value })} onKeyDown={keys} />
          <button type="button" onClick={onPinSave}>
            Pin
          </button>
          <button type="button" onClick={onPinCancel}>
            Cancel
          </button>
          {pinning.error && (
            <div className="tst-pin-error" role="alert">
              {pinning.error}
            </div>
          )}
        </div>
      )}
      {open !== undefined && (
        <ul className="tst-why" aria-label={`Why ${label}`}>
          {open === null && <li className="tst-dim">…</li>}
          {open?.learnt && <li>Learnt: {open.learnt.text}</li>}
          {open?.because.map((b, i) => (
            <li key={i}>{b}</li>
          ))}
          {open && open.because.length === 0 && !open.learnt && <li className="tst-dim">No figures behind it.</li>}
        </ul>
      )}
    </div>
  );
}
