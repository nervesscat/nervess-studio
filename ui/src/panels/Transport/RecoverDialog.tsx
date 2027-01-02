import { useEffect, useState } from "react";
import { api } from "../../api/client";
import type { AutosaveSettings, UnsavedWork } from "../../api/types";
import { useStudio } from "../../store";
import { leaveSong } from "./actions";
import { askConfirm } from "../../overlays/questions";
import { setAutosaveKnown } from "../../layout/closeGuard";
import { contents, fromMinutes, newerBy, shouldAskToRecover, toMinutes } from "./unsaved";
import { DialogClose } from "../../components";
import { when } from "../../lib/when";
import { twinHint } from "../../lib/recent";
import { errorText } from "../../overlays/toasts";
import { Loading } from "../../components/Loading";


/** "Recover unsaved work?": opens by itself when the last session crashed and left autosaves
 * newer than their files; File > Unsaved work opens it any time, with the autosave settings. */
export function RecoverDialog() {
  const dialog = useStudio((s) => s.dialog);
  const setDialog = useStudio((s) => s.setDialog);
  const [work, setWork] = useState<UnsavedWork | null>(null);
  const [settings, setSettings] = useState<AutosaveSettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // At start: ask if the last session crashed.
  useEffect(() => {
    api.files.unsaved().then(
      (u) => {
        setWork(u);
        if (shouldAskToRecover(u) && useStudio.getState().dialog === null) setDialog("unsaved");
      },
      () => {},
    );
  }, [setDialog]);

  useEffect(() => {
    if (dialog !== "unsaved") return;
    setError(null);
    // What was read at the start is old by now, but for a crash, which opens this at once.
    setWork((w) => (w?.crashed ? w : null));
    api.files.unsaved().then(setWork, (e) => setError(errorText(e)));
    api.files.autosaveSettings().then(setSettings, () => {});
  }, [dialog]);

  if (dialog !== "unsaved") return null;
  const crashed = work?.crashed ?? null;
  const items = work?.items ?? [];
  const files = items.flatMap((i) => (i.source ? [{ path: i.source, name: i.name }] : []));

  const run = async (f: () => Promise<unknown>, close = false) => {
    setBusy(true);
    setError(null);
    try {
      await f();
      if (close) setDialog(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const discard = async (question: string, autosave?: string) => {
    if (await askConfirm(question, "Discard", { hint: "It cannot be brought back. The saved files stay as they are.", danger: true }))
      await run(async () => setWork(await api.files.discardUnsaved(autosave)));
  };
  // Closing after a crash means "later": the crash is forgotten, the autosaves stay.
  const close = () => {
    if (crashed) void api.files.dismissCrash().catch(() => {});
    setDialog(null);
  };
  const change = (s: Partial<AutosaveSettings>) =>
    void api.files.setAutosaveSettings(s).then((next) => {
      setSettings(next);
      setAutosaveKnown(next.enabled);
    }, (e) => setError(errorText(e)));

  return (
    <div className="overlay" onPointerDown={close}>
      <div
        className="fd"
        role="dialog"
        aria-label="Unsaved work"
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
        }}
      >
        <div className="help-head">
          {crashed ? "Recover unsaved work?" : "Unsaved work and autosave"}
          <DialogClose onClose={close} />
        </div>
        <div className="fd-body">
          {crashed && (
            <div>
              The studio did not close properly last time ({when(crashed.started * 1000)}). These autosaves hold work that was
              never saved:
            </div>
          )}
          {!work ? (
            !error && <Loading />
          ) : items.length === 0 ? (
            <div className="muted">No unsaved work: every autosave is older than its project file.</div>
          ) : (
            <div className="fd-list">
              {items.map((i) => (
                <div key={i.autosave} className="fd-item rd-item" title={i.source ?? i.autosave}>
                  <span className="rd-what">
                    <span className="fd-name">
                      {i.name}
                      {i.source && <span className="rd-file">{twinHint({ path: i.source, name: i.name }, files)}</span>}
                    </span>
                    <span className="rd-detail">
                      {contents(i)} · {newerBy(i)}
                    </span>
                  </span>
                  <span className="fd-when">{when(i.at * 1000)}</span>
                  <span className="rd-actions">
                    <button
                      className="on"
                      disabled={busy}
                      onClick={async () =>
                        (await leaveSong()) &&
                        void run(async () => {
                          await api.files.recoverUnsaved(i.autosave);
                          useStudio.getState().note("unsaved_work_recover", { autosave: i.autosave });
                        }, true)
                      }
                    >
                      Recover
                    </button>
                    <button
                      disabled={busy}
                      title="Delete this autosave"
                      onClick={() => void discard(`Discard this work on “${i.name}”?`, i.autosave)}
                    >
                      Discard
                    </button>
                  </span>
                </div>
              ))}
            </div>
          )}
          {settings && (
            <>
              <div className="rd-settings">
                <label>
                  <input type="checkbox" checked={settings.enabled} onChange={(e) => change({ enabled: e.target.checked })} />
                  Autosave every
                </label>
                <input
                  type="number"
                  aria-label="Minutes between autosaves"
                  min={0.1}
                  max={60}
                  step={0.5}
                  value={toMinutes(settings.interval_secs)}
                  disabled={!settings.enabled}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (Number.isFinite(v) && v > 0) change({ interval_secs: fromMinutes(v) });
                  }}
                />
                <span>min, and</span>
                <input
                  type="number"
                  aria-label="Seconds after the last edit"
                  min={0}
                  max={600}
                  step={1}
                  value={settings.idle_secs}
                  disabled={!settings.enabled}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (Number.isFinite(v) && v >= 0) change({ idle_secs: Math.round(v) });
                  }}
                />
                <span>s after the last edit (0: off)</span>
              </div>
              <div className="rd-settings">
                <span>Keep</span>
                <input
                  type="number"
                  aria-label="Previous versions to keep"
                  min={0}
                  max={100}
                  step={1}
                  value={settings.backups_keep}
                  title="Previous versions each save keeps in Backup/ next to the project"
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (Number.isFinite(v) && v >= 0) change({ backups_keep: Math.min(100, Math.round(v)) });
                  }}
                />
                <span>previous versions of each project (0: none)</span>
              </div>
            </>
          )}
          {error && <div className="fd-error">{error}</div>}
        </div>
        <div className="fd-foot">
          {items.length > 1 && (
            <button
              disabled={busy}
              onClick={() => void discard(`Discard all ${items.length} autosaves listed?`)}
              title="Delete every autosave listed"
            >
              Discard all
            </button>
          )}
          <button onClick={close}>{crashed ? "Later" : "Close"}</button>
        </div>
      </div>
    </div>
  );
}
