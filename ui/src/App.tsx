import { retryPeaks } from "./lib/peaks";
import { useCrashNotice } from "./panels/DeviceRack/PluginCrash";
import { useMissingNotice } from "./lib/missingNotice";
import { useEffect, useLayoutEffect } from "react";
import { api, subscribe } from "./api/client";
import { useStudio } from "./store";
import { applyTheme } from "./layout/theme";
import { Shell } from "./layout/Shell";
import { globalShortcuts } from "./shortcuts/global";
import { installShortcuts, listShortcuts, registerShortcuts } from "./shortcuts";
import { installDesktopMenu } from "./desktop";
import { installFileDrop } from "./lib/fileDrop";
import { installCloseGuard, loadAutosaveKnown } from "./layout/closeGuard";
import { TransportBar } from "./panels/Transport";
import { TokenPrompt } from "./overlays/TokenPrompt";
import { Browser } from "./panels/Browser";
import { Playlist } from "./panels/Playlist";
import { PianoRoll } from "./panels/PianoRoll";
import { Mixer } from "./panels/Mixer";
import { Meters } from "./panels/Meters";
import { DeviceRack } from "./panels/DeviceRack";
import { ActionLog } from "./panels/ActionLog";
import { Inbox } from "./panels/Inbox";
import { AgentPanel } from "./panels/Agent";
import { InputPanel } from "./panels/Input";
import { ControllersPanel } from "./panels/Controllers";
import { MidiMonitor } from "./panels/MidiMonitor";
import { UndoHistory } from "./overlays/UndoHistory";
import { ContextMenuHost } from "./overlays/ContextMenu";
import { Ask } from "./overlays/Ask";
import { AskAgent } from "./overlays/AskAgent";
import { ConnectAgent } from "./overlays/ConnectAgent";
import { keepFocus } from "./layout/focus";
import { loadUserPresets } from "./lib/userPresets";
import { installCancelDrag } from "./lib/cancelDrag";
import { installSongPlace } from "./layout/songPlace";
import { installSongView } from "./layout/songView";
import { installSongReplaced } from "./overlays/songReplaced";
import { Preferences } from "./overlays/Preferences";
import { Toasts } from "./overlays/Toasts";
import { toast } from "./overlays/toasts";
import { Welcome } from "./overlays/Welcome";
import { Presets } from "./panels/Presets";
import { SavePresetHost } from "./panels/Presets/SavePreset";
import { receiveExportMessage } from "./panels/Export/job";
import { Taste } from "./panels/Taste";
import { Routing } from "./panels/Routing";

/** The window title: project name and an unsaved-changes mark. Its own component, so the first
 *  edit of a saved project (which flips the mark) does not re-render the whole studio. */
function WindowTitle() {
  const title = useStudio((s) => (s.project ? `${s.project.file?.dirty ? "● " : ""}${s.project.name} — nervess studio` : "nervess studio"));
  useEffect(() => {
    document.title = title;
  }, [title]);
  useMissingNotice();
  useCrashNotice();
  return null;
}

/** The studio window: transport on top, browser left, arrangement centre, editors below, agent inbox, agent panel and log right. */
export function App() {
  useEffect(() => {
    const s = useStudio.getState();
    const readDevices = () => void api.devices().then(s.setDevices).catch(() => {});
    readDevices();
    const unsubscribe = subscribe({
      project: s.setProject,
      transport: s.setTransport,
      io: s.setIo,
      export: receiveExportMessage,
      devices: readDevices,
      connection: (connected) => {
        s.setConnected(connected);
        // Ask again on every (re)connect: the studio may have been restarted or upgraded.
        if (connected) {
          void s.loadIo();
          retryPeaks();
          void loadUserPresets();
        }
      },
      shutdown: () => toast("The studio is stopping (unsaved changes were autosaved); reconnecting when it is back", "info"),
    });
    // Before the shortcuts: an Escape that ends a drag is not theirs.
    const undrag = installCancelDrag();
    const uninstall = installShortcuts();
    const unkeep = keepFocus();
    const unview = installSongView();
    const untell = installSongReplaced();
    const unplace = installSongPlace();
    const unregister = registerShortcuts("global", globalShortcuts());
    // Every registered shortcut, the panels' too, so the native Track and Insert menus reach them.
    const uninstallMenu = installDesktopMenu(() => listShortcuts().map((s) => s.def));
    const uninstallDrop = installFileDrop();
    loadAutosaveKnown();
    const uninstallGuard = installCloseGuard(() => !!useStudio.getState().project?.file?.dirty);
    return () => {
      uninstallGuard();
      untell();
      uninstallDrop();
      uninstallMenu();
      unsubscribe();
      uninstall();
      undrag();
      unkeep();
      unview();
      unplace();
      unregister();
    };
  }, []);

  const theme = useStudio((s) => s.ui.theme);
  // Before any panel's paint effect, so canvases read the new colours.
  useLayoutEffect(() => applyTheme(theme), [theme]);

  return (
    <>
      <WindowTitle />
      <Shell
        transport={<TransportBar />}
        browser={<Browser />}
        playlist={<Playlist />}
        editors={{ pianoroll: <PianoRoll />, mixer: <Mixer />, meters: <Meters />, rack: <DeviceRack />, presets: <Presets />, taste: <Taste />, input: <InputPanel />, controllers: <ControllersPanel />, midimon: <MidiMonitor />, routing: <Routing /> }}
        log={
          <div className="side-stack">
            <Inbox />
            <AgentPanel />
            <ActionLog />
          </div>
        }
      />
      <UndoHistory />
      <ContextMenuHost />
      <Toasts />
      <AskAgent />
      <Ask />
      <SavePresetHost />
      <ConnectAgent />
      <Welcome />
      <Preferences />
      <TokenPrompt />
    </>
  );
}
