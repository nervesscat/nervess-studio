import type { Command } from "../api/types";
import { cycleArea, focusArea } from "../layout/focus";
import { layoutPatch, type LayoutPreset } from "../layout/presets";
import { applyWorkspace } from "../layout/workspaceController";
import { toggleDock } from "../layout/dock";
import { nextTheme } from "../layout/theme";
import { beatsPerBar } from "../lib/time";
import { newProject, openImport } from "../panels/Transport/actions";
import { captureMidi } from "../panels/Transport/RecordControls";
import { currentBeat, DEFAULT_UI, useStudio, type BottomTab } from "../store";
import { toggleMaximizeEditor } from "../layout/maximize";
import { nudgeTempo, songEndBeat, stepBar } from "./nudge";
import { openContextMenuForFocus } from "./contextKey";
import type { Shortcut } from "./registry";

const st = () => useStudio.getState();
const run = (cmd: Command) => void st().run(cmd);

/**
 * The studio-wide keys (FL / Ableton habits). Panels add their own under their scope, and a
 * panel's key wins while it has focus (Ctrl+L in the playlist loops the selected clips).
 */
export function globalShortcuts(): Shortcut[] {
  return [
    // Transport
    { keys: "Space", label: "Play / stop", group: "Transport", run: () => void st().togglePlay() },
    { keys: "Home", label: "Go to start", group: "Transport", run: () => void st().seek(0) },
    { keys: "End", label: "Go to the song end", group: "Transport", run: () => void st().seek(songEnd()) },
    { keys: "Ctrl+ArrowLeft", label: "Playhead back one bar", group: "Transport", repeat: true, run: () => stepPlayhead(-1) },
    { keys: "Ctrl+ArrowRight", label: "Playhead forward one bar", group: "Transport", repeat: true, run: () => stepPlayhead(1) },
    { keys: "Ctrl+L", label: "Loop on / off", group: "Transport", run: () => void st().toggleLoop() },
    { keys: ["Shift+R", "*", "Ctrl+R"], label: "Record / stop recording", group: "Transport", run: () => void st().toggleRecord() },
    { keys: "Shift+Alt+R", label: "Capture MIDI (what was just played)", group: "Transport", run: () => void captureMidi() },
    { keys: "Ctrl+M", label: "Metronome on / off", group: "Transport", run: () => void st().toggleMetronome() },
    { keys: "Ctrl+ArrowUp", label: "Tempo +1 BPM", group: "Transport", repeat: true, run: () => tempoBy(1) },
    { keys: "Ctrl+ArrowDown", label: "Tempo −1 BPM", group: "Transport", repeat: true, run: () => tempoBy(-1) },
    { keys: "Ctrl+Shift+ArrowUp", label: "Tempo +0.1 BPM", group: "Transport", repeat: true, run: () => tempoBy(0.1) },
    { keys: "Ctrl+Shift+ArrowDown", label: "Tempo −0.1 BPM", group: "Transport", repeat: true, run: () => tempoBy(-0.1) },

    // Edit
    { keys: "Ctrl+Z", label: "Undo", group: "Edit", repeat: true, run: () => void st().undo() },
    { keys: ["Ctrl+Shift+Z", "Ctrl+Y"], label: "Redo", group: "Edit", repeat: true, run: () => void st().redo() },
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

    { keys: ["Shift+F10", "ContextMenu"], label: "Open the menu of the focused item", group: "Edit", run: () => void openContextMenuForFocus() },

    // File
    // Browsers keep Ctrl+N for a new window; Ctrl+Alt+N always reaches the studio.
    { keys: ["Ctrl+N", "Ctrl+Alt+N"], label: "New project", group: "File", run: () => void newProject() },
    { keys: "Ctrl+O", label: "Open project…", group: "File", inInputs: true, run: () => st().setDialog("open") },
    { keys: "Ctrl+S", label: "Save project", group: "File", inInputs: true, run: () => void st().saveProject() },
    { keys: "Ctrl+Shift+S", label: "Save as…", group: "File", inInputs: true, run: () => st().setDialog("saveAs") },
    { keys: "Ctrl+I", label: "Import MIDI, audio or DAWproject…", group: "File", run: openImport },
    { keys: "Ctrl+Shift+E", label: "Export…", group: "File", run: () => st().setDialog("export") },

    // View (FL's F-keys)
    { keys: "F5", label: "Focus playlist", group: "View", run: () => focusArea("playlist") },
    { keys: "Ctrl+F6", label: "Focus the next panel", group: "View", inInputs: true, run: () => cycleArea(1) },
    { keys: "Ctrl+Shift+F6", label: "Focus the previous panel", group: "View", inInputs: true, run: () => cycleArea(-1) },
    { keys: "Ctrl+Alt+T", label: "Next colour theme", group: "View", run: () => st().setUi({ theme: nextTheme(st().ui.theme) }) },
    { keys: ["F6", "Alt+3"], label: "Device rack", group: "View", run: () => showTab("rack") },
    { keys: ["F7", "Alt+1"], label: "Piano roll", group: "View", run: () => showTab("pianoroll") },
    { keys: "Alt+4", label: "Presets", group: "View", run: () => showTab("presets") },
    { keys: "Alt+9", label: "Taste profile", group: "View", run: () => showTab("taste") },
    { keys: ["F8", "Ctrl+B"], label: "Browser", group: "View", run: () => st().setUi({ browserOpen: !st().ui.browserOpen }) },
    { keys: ["F9", "Alt+2"], label: "Mixer", group: "View", run: () => showTab("mixer") },
    { keys: ["F10", "Ctrl+Shift+L"], label: "Action log", group: "View", run: () => st().setUi({ logOpen: !st().ui.logOpen }) },
    { keys: "Alt+5", label: "Agent panel", group: "View", run: showAgent },
    { keys: "Alt+6", label: "Input (MIDI, audio, mappings)", group: "View", run: () => showTab("input") },
    { keys: "Alt+7", label: "Controllers (scripts, test, what the knobs control)", group: "View", run: () => showTab("controllers") },
    { keys: "Alt+8", label: "MIDI monitor", group: "View", run: () => showTab("midimon") },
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
    {
      keys: ["Ctrl+K", "Ctrl+Shift+P"],
      label: "Command palette",
      group: "View",
      inInputs: true,
      run: () => st().setDialog(st().dialog === "palette" ? null : "palette"),
    },
    { keys: ["F1", "?"], label: "Keyboard map", group: "View", run: () => st().setUi({ helpOpen: !st().ui.helpOpen }) },

    // Layout
    // Workspaces: each keeps the layout it was left in; its own key again starts it over.
    { keys: "Ctrl+Alt+1", label: "Layout: arrange", group: "Layout", run: () => applyWorkspace("arrange") },
    { keys: "Ctrl+Alt+2", label: "Layout: edit", group: "Layout", run: () => applyWorkspace("edit") },
    { keys: "Ctrl+Alt+3", label: "Layout: mix", group: "Layout", run: () => applyWorkspace("mix") },
    { keys: "Ctrl+Alt+4", label: "Layout: sound design", group: "Layout", run: () => applyWorkspace("sound") },
    { keys: "Ctrl+Shift+F", label: "Hide / show side panes", group: "Layout", run: () => applyLayout("focus") },
    { keys: "Ctrl+Alt+0", label: "Reset layout", group: "Layout", run: () => applyLayout("reset") },
    {
      keys: "Ctrl+Shift+Enter",
      label: "Maximise / restore the editor area",
      group: "Layout",
      run: () => {
        toggleMaximizeEditor(() => st().ui, st().setUi, DEFAULT_UI.bottomHeight);
        requestAnimationFrame(() => focusArea(st().ui.bottomTab));
      },
    },
    { keys: "Ctrl+Alt+S", label: "Swap the side panes (browser ⇄ log)", group: "Layout", run: toggleDock },
  ];
}

/** F-key habit: the tab already shown hides the editor area; another one switches and focuses it. */
function showTab(tab: BottomTab) {
  st().toggleBottom(tab);
  if (st().ui.bottomOpen) requestAnimationFrame(() => focusArea(tab));
}

/** Unfolds the agent panel (opening the right pane if needed), or folds it when it shows. */
function showAgent() {
  const ui = st().ui;
  if (ui.logOpen && ui.agentOpen) st().setUi({ agentOpen: false });
  else st().setUi({ logOpen: true, agentOpen: true });
}

function applyLayout(preset: LayoutPreset) {
  st().setUi(layoutPatch(preset, st().ui, window.innerHeight));
  if (preset === "edit" || preset === "mix") requestAnimationFrame(() => focusArea(st().ui.bottomTab));
}

function songEnd(): number {
  const p = st().project;
  return p ? songEndBeat(p.clips, p.loop_region) : 0;
}

function stepPlayhead(dir: -1 | 1) {
  const p = st().project;
  const bar = p ? beatsPerBar(p.time_signature) : 4;
  void st().seek(stepBar(currentBeat(), bar, dir));
}

/** The tempo last sent, so held keys keep counting before the project comes back. */
let pendingTempo: { bpm: number; at: number } | null = null;

function tempoBy(delta: number) {
  const p = st().project;
  if (!p) return;
  const now = performance.now();
  const from = pendingTempo && now - pendingTempo.at < 600 ? pendingTempo.bpm : p.tempo_bpm;
  const bpm = nudgeTempo(from, delta);
  if (bpm === from) return;
  pendingTempo = { bpm, at: now };
  run({ type: "set_tempo", bpm });
}
