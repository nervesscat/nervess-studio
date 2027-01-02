import { useEffect, useLayoutEffect, useState } from "react";
import { api } from "../../api/client";
import type { AudioInfo, DemoEntry } from "../../api/types";
import { useStudio } from "../../store";
import { leaveSong } from "../../panels/Transport/actions";
import { hasSeenWelcome, markWelcomeSeen, onShowWelcome } from "./seen";
import { clipToShow, cardPosition, spotlight, stepTo, TOUR_STEPS, type Box } from "./tour";
import "./welcome.css";
import { DialogClose } from "../../components";
import { noSound, startedSilent } from "../../lib/noSound";

const st = useStudio.getState;
const GETTING_STARTED = "https://github.com/nervesscat/nervess-studio/blob/main/docs/manual/getting-started.md";
const fail = (e: unknown) => st().setError(e instanceof Error ? e.message : String(e));

/**
 * The first-run welcome: audio output status, a demo song to open (or the start page for a blank
 * project or a template), and a five-stop tour of the window. Shown once per browser, after any
 * dialog that is up (the start page opens itself on a blank project); Help shows it again.
 */
export function Welcome() {
  const [open, setOpen] = useState(() => !hasSeenWelcome());
  const [tour, setTour] = useState<number | null>(null);
  const dialogUp = useStudio((s) => s.dialog !== null);

  useEffect(() => onShowWelcome(() => setOpen(true)), []);

  const dismiss = () => {
    markWelcomeSeen();
    setOpen(false);
  };

  if (tour !== null) return <Tour index={tour} onStep={setTour} />;
  if (!open || dialogUp) return null;
  return (
    <WelcomeSheet
      onClose={dismiss}
      onTour={() => {
        dismiss();
        setTour(0);
      }}
    />
  );
}

function WelcomeSheet({ onClose, onTour }: { onClose: () => void; onTour: () => void }) {
  const [audio, setAudio] = useState<AudioInfo | null>(null);
  const [demos, setDemos] = useState<DemoEntry[]>([]);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    api.audio().then(setAudio, () => setAudio(null));
    api.files.demos().then(setDemos, () => setDemos([]));
  }, []);

  const start = (f: () => unknown) => async () => {
    setBusy(true);
    try {
      await f();
      onClose();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="overlay" onPointerDown={onClose}>
      <div
        className="fd welcome"
        role="dialog"
        aria-label="Welcome"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") onClose();
        }}
      >
        <div className="help-head">
          Welcome to nervess studio
          <DialogClose onClose={onClose} />
        </div>
        <div className="fd-body">
          <section>
            <h4>Audio output</h4>
            {audio ? (
              <div className={audio.device ? "" : startedSilent(audio) ? "muted" : "welcome-warn"}>
                {noSound(audio) ?? `${audio.device}, ${audio.sample_rate / 1000} kHz, ${audio.channels} channels`}
              </div>
            ) : (
              <div className="muted">Asking the studio…</div>
            )}
            <div className="welcome-row">
              {audio && !audio.device && !startedSilent(audio) && (
                <button disabled={busy} onClick={() => api.reopenAudio().then(setAudio, fail)} title="Open the default output device again">
                  Try again
                </button>
              )}
              <button
                disabled={busy}
                onClick={() => {
                  onClose();
                  st().setDialog("audio");
                }}
              >
                Audio settings…
              </button>
              <button onClick={() => window.open(GETTING_STARTED, "_blank", "noopener,noreferrer")}>Getting started guide</button>
            </div>
          </section>
          <section>
            <h4>Start a song</h4>
            <div className="welcome-grid">
              <button
                disabled={busy}
                onClick={() => {
                  onClose();
                  st().setDialog("start");
                }}
              >
                <b>Start page…</b>
                <span>Blank, from a genre template, or a recent song</span>
              </button>
              {demos.map((d) => (
                <button
                  key={d.id}
                  disabled={busy}
                  title={`Open the demo “${d.name}” (unsaved: Save asks where to keep your copy)`}
                  onClick={start(async () => {
                    if (!(await leaveSong())) return;
                    await api.files.openDemo(d.id);
                    st().note("project_open", { demo: d.id, name: d.name });
                  })}
                >
                  <b>{d.name}</b>
                  <span>{d.style}</span>
                </button>
              ))}
            </div>
          </section>
        </div>
        <div className="fd-foot">
          <button onClick={onClose}>Close</button>
          <button className="on" autoFocus onClick={onTour}>
            Take the tour
          </button>
        </div>
      </div>
    </div>
  );
}

function Tour({ index, onStep }: { index: number; onStep: (i: number | null) => void }) {
  const step = TOUR_STEPS[index];
  const [box, setBox] = useState<Box | null>(null);

  useLayoutEffect(() => {
    if (step.show) st().setUi(step.show);
    const clip = step.id === "pianoroll" && st().selectedClip === null ? clipToShow(st().project) : null;
    if (clip) st().select(clip);
    const measure = () => {
      const el = document.querySelector(step.target);
      const r = el?.getBoundingClientRect();
      const view = { width: window.innerWidth, height: window.innerHeight };
      setBox(r && r.width > 0 ? spotlight(r, view) : null);
    };
    // After the layout change paints.
    const raf = requestAnimationFrame(measure);
    window.addEventListener("resize", measure);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("resize", measure);
    };
  }, [step]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onStep(null);
      else if (e.key === "ArrowRight" || e.key === "Enter") onStep(stepTo(index, 1));
      else if (e.key === "ArrowLeft") onStep(stepTo(index, -1));
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    // Capture: ahead of the global shortcuts.
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [index, onStep]);

  const view = { width: window.innerWidth, height: window.innerHeight };
  const at = box ? cardPosition(box, view) : { left: view.width / 2 - 160, top: view.height / 2 - 75 };
  const last = index === TOUR_STEPS.length - 1;

  return (
    <div className="tour" onPointerDown={(e) => e.stopPropagation()}>
      {box && <div className="tour-spot" style={box} />}
      <div className="tour-card" role="dialog" aria-label={`Tour: ${step.title}`} style={at}>
        <div className="tour-count">
          {index + 1} / {TOUR_STEPS.length}
        </div>
        <div className="tour-title">{step.title}</div>
        <div className="tour-body">{step.body}</div>
        <div className="tour-foot">
          <button onClick={() => onStep(null)}>Skip</button>
          <span className="tour-fill" />
          <button disabled={index === 0} onClick={() => onStep(stepTo(index, -1))}>
            Back
          </button>
          <button className="on" autoFocus onClick={() => onStep(stepTo(index, 1))}>
            {last ? "Done" : "Next"}
          </button>
        </div>
      </div>
    </div>
  );
}
