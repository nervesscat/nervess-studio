import { focusArea } from "../layout/focus";
import { useStudio } from "../store";
import type { Shortcut } from "./registry";

const st = () => useStudio.getState();

/** The studio-wide keys (FL / Ableton habits). Panels add their own under their scope. */
export function globalShortcuts(): Shortcut[] {
  return [
    { keys: "Space", label: "Play / stop", group: "Transport", run: () => void st().togglePlay() },
    { keys: "Home", label: "Go to start", group: "Transport", run: () => void st().seek(0) },
    { keys: "Ctrl+L", label: "Loop on / off", group: "Transport", run: () => void st().toggleLoop() },
    { keys: "Ctrl+R", label: "Record arm", group: "Transport", run: () => st().toggleRecord() },
    { keys: "Ctrl+Z", label: "Undo", group: "Edit", repeat: true, run: () => void st().undo() },
    { keys: ["Ctrl+Shift+Z", "Ctrl+Y"], label: "Redo", group: "Edit", repeat: true, run: () => void st().redo() },
    { keys: "Ctrl+S", label: "Save project", group: "File", inInputs: true, run: () => void st().saveProject() },
    { keys: "Ctrl+Shift+S", label: "Save as…", group: "File", inInputs: true, run: () => st().setDialog("saveAs") },
    { keys: "Ctrl+Shift+E", label: "Export audio (WAV)…", group: "File", run: () => st().setDialog("export") },
    { keys: "Ctrl+O", label: "Open project…", group: "File", inInputs: true, run: () => st().setDialog("open") },
    { keys: "F5", label: "Focus playlist", group: "View", run: () => focusArea("playlist") },
    { keys: ["F6", "Alt+3"], label: "Device rack", group: "View", run: () => showTab("rack") },
    { keys: ["F7", "Alt+1"], label: "Piano roll", group: "View", run: () => showTab("pianoroll") },
    { keys: ["F9", "Alt+2"], label: "Mixer", group: "View", run: () => showTab("mixer") },
    {
      keys: "Ctrl+F",
      label: "Search devices and presets",
      group: "View",
      inInputs: true,
      run: () => {
        st().setUi({ browserOpen: true });
        requestAnimationFrame(() => document.querySelector<HTMLInputElement>(".br-search input")?.select());
      },
    },
    { keys: ["F8", "Ctrl+B"], label: "Browser", group: "View", run: () => st().setUi({ browserOpen: !st().ui.browserOpen }) },
    { keys: ["F10", "Ctrl+Shift+L"], label: "Action log", group: "View", run: () => st().setUi({ logOpen: !st().ui.logOpen }) },
    {
      keys: ["Ctrl+K", "Ctrl+Shift+P"],
      label: "Command palette",
      group: "View",
      inInputs: true,
      run: () => st().setDialog(st().dialog === "palette" ? null : "palette"),
    },
    { keys: ["F1", "?"], label: "Shortcut sheet", group: "View", run: () => st().setUi({ helpOpen: !st().ui.helpOpen }) },
    {
      keys: "Escape",
      label: "Close sheet / clear selection",
      group: "Edit",
      run: () => {
        if (st().dialog) st().setDialog(null);
        else if (st().ui.helpOpen) st().setUi({ helpOpen: false });
        else st().select({ selectedClips: [], selectedClip: null });
      },
    },
  ];
}

/** F-key habit: the tab already shown hides the editor area; another one switches and focuses it. */
function showTab(tab: "pianoroll" | "mixer" | "rack") {
  st().toggleBottom(tab);
  if (st().ui.bottomOpen) requestAnimationFrame(() => focusArea(tab));
}
