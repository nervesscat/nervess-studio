import { useEffect, useLayoutEffect } from "react";
import { api, subscribe } from "./api/client";
import { useStudio } from "./store";
import { applyTheme } from "./layout/theme";
import { Shell } from "./layout/Shell";
import { globalShortcuts } from "./shortcuts/global";
import { installShortcuts, registerShortcuts } from "./shortcuts";
import { installDesktopMenu } from "./desktop";
import { TransportBar } from "./panels/Transport";
import { Browser } from "./panels/Browser";
import { Playlist } from "./panels/Playlist";
import { PianoRoll } from "./panels/PianoRoll";
import { Mixer } from "./panels/Mixer";
import { DeviceRack } from "./panels/DeviceRack";
import { ActionLog } from "./panels/ActionLog";
import { Inbox } from "./panels/Inbox";
import { UndoHistory } from "./overlays/UndoHistory";
import { ContextMenuHost } from "./overlays/ContextMenu";

/** The studio window: transport on top, browser left, arrangement centre, editors below, agent inbox and log right. */
export function App() {
  const error = useStudio((s) => s.error);
  const setError = useStudio((s) => s.setError);

  useEffect(() => {
    const s = useStudio.getState();
    api.devices().then(s.setDevices).catch(() => {});
    const unsubscribe = subscribe({
      project: s.setProject,
      transport: s.setTransport,
      connection: s.setConnected,
    });
    const uninstall = installShortcuts();
    const unregister = registerShortcuts("global", globalShortcuts());
    const uninstallMenu = installDesktopMenu(globalShortcuts);
    return () => {
      uninstallMenu();
      unsubscribe();
      uninstall();
      unregister();
    };
  }, []);

  const theme = useStudio((s) => s.ui.theme);
  // Before any panel's paint effect, so canvases read the new colours.
  useLayoutEffect(() => applyTheme(theme), [theme]);

  // The window title: project name and an unsaved-changes mark.
  const title = useStudio((s) => (s.project ? `${s.project.file?.dirty ? "● " : ""}${s.project.name} — nervess studio` : "nervess studio"));
  useEffect(() => {
    document.title = title;
  }, [title]);

  // Errors fade after a few seconds.
  useEffect(() => {
    if (!error) return;
    const t = setTimeout(() => setError(null), 5000);
    return () => clearTimeout(t);
  }, [error, setError]);

  return (
    <>
      <Shell
        transport={<TransportBar />}
        browser={<Browser />}
        playlist={<Playlist />}
        editors={{ pianoroll: <PianoRoll />, mixer: <Mixer />, rack: <DeviceRack /> }}
        log={
          <div className="side-stack">
            <Inbox />
            <ActionLog />
          </div>
        }
      />
      <UndoHistory />
      <ContextMenuHost />
      {error && (
        <div className="toast-error" onClick={() => setError(null)}>
          {error}
        </div>
      )}
    </>
  );
}
