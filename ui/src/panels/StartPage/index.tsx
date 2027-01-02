import { useEffect, useRef, useState } from "react";
import { api } from "../../api/client";
import type { DemoEntry, StartPageData, Template } from "../../api/types";
import { ProjectThumb } from "../../components/ProjectThumb";
import { useStudio } from "../../store";
import { leaveSong } from "../Transport/actions";
import { clock } from "../Transport/versions";
import { shouldAskToRecover } from "../Transport/unsaved";
import { byGenre, isBlank, setStartPageEnabled, startPageEnabled } from "./model";
import "./start.css";
import { DialogClose } from "../../components";
import { twinHint } from "../../lib/recent";
import { when } from "../../lib/when";
import { errorText } from "../../overlays/toasts";
import { Loading } from "../../components/Loading";

/** The start page: recent projects (thumbnail, tempo, length), a new project blank or from a
 * template by genre, and the demo songs. Opens by itself when the studio starts on a blank
 * project (unless turned off), and from File > Start page. */
export function StartPage() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const project = useStudio((s) => s.project);
  const [data, setData] = useState<StartPageData | null>(null);
  const [templates, setTemplates] = useState<Template[]>([]);
  const [demos, setDemos] = useState<DemoEntry[]>([]);
  const [auto, setAuto] = useState(startPageEnabled);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const decided = useRef(false);

  // Once, when the first project arrives: a blank one gets the start page.
  useEffect(() => {
    if (decided.current || !project) return;
    decided.current = true;
    if (!startPageEnabled() || !isBlank(project)) return;
    // "Recover unsaved work?" comes first after a crash.
    api.files.unsaved().then(
      (u) => {
        if (!shouldAskToRecover(u) && useStudio.getState().dialog === null) setDialog("start");
      },
      () => {
        if (useStudio.getState().dialog === null) setDialog("start");
      },
    );
  }, [project, setDialog]);

  useEffect(() => {
    if (dialog !== "start") return;
    setError(null);
    api.files.start().then(setData, (e) => setError(errorText(e)));
    api.templates.list().then(setTemplates, () => setTemplates([]));
    api.files.demos().then(setDemos, () => setDemos([]));
  }, [dialog]);

  if (dialog !== "start") return null;
  const close = () => setDialog(null);
  const run = async (what: string, detail: unknown, f: () => Promise<unknown>) => {
    if (!(await leaveSong())) return;
    setBusy(true);
    setError(null);
    try {
      await f();
      useStudio.getState().note(what, detail);
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="overlay" onPointerDown={close}>
      <div
        className="sp"
        role="dialog"
        aria-label="Start page"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <div className="help-head">
          nervess studio
          <DialogClose onClose={close} />
        </div>
        <div className="sp-body">
          <section className="sp-col sp-recent">
            <h4>Recent</h4>
            {!data && !error && <Loading />}
            {data && data.recent.length === 0 && <div className="muted">Nothing yet: start something new.</div>}
            {data?.recent.map((r) => (
              <button
                key={r.path}
                className="sp-card"
                title={r.path}
                disabled={busy}
                onClick={() => void run("project_open", { path: r.path }, () => api.files.open(r.path))}
              >
                <ProjectThumb rows={r.summary?.thumbnail ?? []} width={88} height={34} />
                <span className="sp-card-text">
                  <span className="sp-name">
                    {r.name}
                    {twinHint(r, data.recent) && <span className="sp-file">{twinHint(r, data.recent)}</span>}
                  </span>
                  <span className="sp-meta">
                    {r.summary
                      ? `${Math.round(r.summary.tempo_bpm * 10) / 10} bpm · ${clock(r.summary.duration_secs)} · ${r.summary.tracks} ${r.summary.tracks === 1 ? "track" : "tracks"}`
                      : "cannot be read"}
                  </span>
                </span>
                <span className="sp-when">{when(r.at * 1000)}</span>
              </button>
            ))}
            <button className="sp-link" onClick={() => setDialog("open")}>
              Open another project…
            </button>
          </section>
          <section className="sp-col">
            <h4>New</h4>
            <button className="sp-card sp-new" disabled={busy} onClick={() => void run("project_new", {}, () => api.files.new())}>
              <span className="sp-name">Empty project</span>
              <span className="sp-meta">120 bpm, 4/4, no tracks</span>
            </button>
            {byGenre(templates).flatMap(([genre, list]) =>
              list.map((t) => {
                // The genre only where the name does not already say it.
                const about = [t.genre && genre !== t.name ? genre : "", t.description].filter(Boolean).join(" · ");
                return (
                  <button
                    key={t.name}
                    className="sp-card sp-new"
                    data-testid="template"
                    title={about || t.name}
                    disabled={busy}
                    onClick={() => void run("template_new", { template: t.name }, () => api.templates.new(t.name))}
                  >
                    <span className="sp-name">{t.name}</span>
                    {about && <span className="sp-meta">{about}</span>}
                  </button>
                );
              }),
            )}
          </section>
          {demos.length > 0 && (
            <section className="sp-col">
              <h4>Demo songs</h4>
              {demos.map((d) => (
                <button
                  key={d.id}
                  className="sp-card sp-new"
                  title={d.style}
                  disabled={busy}
                  onClick={() => void run("project_open", { demo: d.id, name: d.name }, () => api.files.openDemo(d.id))}
                >
                  <span className="sp-name">{d.name}</span>
                  <span className="sp-meta">{d.style}</span>
                </button>
              ))}
            </section>
          )}
        </div>
        {error && <div className="fd-error sp-error">{error}</div>}
        <div className="fd-foot">
          <label className="sp-auto">
            <input
              type="checkbox"
              checked={auto}
              onChange={(e) => {
                setAuto(e.target.checked);
                setStartPageEnabled(e.target.checked);
              }}
            />
            Show at start
          </label>
          <button onClick={close}>Close</button>
        </div>
      </div>
    </div>
  );
}
