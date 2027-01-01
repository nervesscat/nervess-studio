import { meterRuns, stepBarIn } from "../lib/meter";
import type { Command } from "../api/types";
import { cycleArea, focusArea } from "../layout/focus";
import { layoutPatch, type LayoutPreset } from "../layout/presets";
import { applyWorkspace } from "../layout/workspaceController";
import { toggleDock } from "../layout/dock";
import { nextTheme } from "../layout/theme";
import { tempoAt, tempoCommand } from "../lib/tempoHere";
import { newProject, openImport } from "../panels/Transport/actions";
import { captureMidi } from "../panels/Transport/RecordControls";
import { currentBeat, DEFAULT_UI, useStudio, type BottomTab } from "../store";
import { toggleMaximizeEditor } from "../layout/maximize";
import { nudgeTempo, songEndBeat } from "./nudge";
import { openContextMenuForFocus } from "./contextKey";
import type { Shortcut } from "./registry";
import { bindKeys, GLOBAL_KEYS } from "./keymap";

const st = () => useStudio.getState();
const run = (cmd: Command) => void st().run(cmd);

/**
 * The studio-wide keys (FL / Ableton habits). Their keys and labels are in keymap.ts (GLOBAL_KEYS);
 * panels add their own under their scope, and a panel's key wins while it has focus (Ctrl+L in
 * the playlist loops the selected clips).
 */
export function globalShortcuts(): Shortcut[] {
  return bindKeys(GLOBAL_KEYS, {
    // Transport
    "Play / stop": () => void st().togglePlay(),
    "Go to start": () => void st().seek(0),
    "Go to the song end": () => void st().seek(songEnd()),
    "Playhead back one bar": () => stepPlayhead(-1),
    "Playhead forward one bar": () => stepPlayhead(1),
    "Loop on / off": () => void st().toggleLoop(),
    "Record / stop recording": () => void st().toggleRecord(),
    "Capture MIDI (what was just played)": () => void captureMidi(),
    "Metronome on / off": () => void st().toggleMetronome(),
    "Tempo +1 BPM": () => tempoBy(1),
    "Tempo −1 BPM": () => tempoBy(-1),
    "Tempo +0.1 BPM": () => tempoBy(0.1),
    "Tempo −0.1 BPM": () => tempoBy(-0.1),

    // Edit
    Undo: () => void st().undo(),
    Redo: () => void st().redo(),
    "Close sheet / clear selection": () => {
      if (st().dialog) st().setDialog(null);
      else if (st().ui.helpOpen) st().setUi({ helpOpen: false });
      else st().select({ selectedClips: [], selectedClip: null });
    },
    "Open the menu of the focused item": () => void openContextMenuForFocus(),

    // File
    "New project": () => void newProject(),
    "Open project…": () => st().setDialog("open"),
    "Save project": () => void st().saveProject(),
    "Save as…": () => st().setDialog("saveAs"),
    "Import MIDI, audio or DAWproject…": openImport,
    "Export…": () => st().setDialog("export"),

    // View (FL's F-keys)
    "Focus playlist": () => focusArea("playlist"),
    "Focus the next panel": () => cycleArea(1),
    "Focus the previous panel": () => cycleArea(-1),
    "Next colour theme": () => st().setUi({ theme: nextTheme(st().ui.theme) }),
    "Device rack": () => showTab("rack"),
    "Piano roll": () => showTab("pianoroll"),
    Presets: () => showTab("presets"),
    "Taste profile": () => showTab("taste"),
    Routing: () => showTab("routing"),
    Meters: () => showTab("meters"),
    Browser: () => st().setUi({ browserOpen: !st().ui.browserOpen }),
    Mixer: () => showTab("mixer"),
    "Action log": () => st().setUi({ logOpen: !st().ui.logOpen }),
    "Agent panel": showAgent,
    "Input (MIDI, audio, mappings)": () => showTab("input"),
    "Controllers (scripts, test, what the knobs control)": () => showTab("controllers"),
    "MIDI monitor": () => showTab("midimon"),
    "Search devices and presets": () => {
      st().setUi({ browserOpen: true });
      requestAnimationFrame(() => document.querySelector<HTMLInputElement>(".br-search input")?.select());
    },
    "Command palette": () => st().setDialog(st().dialog === "palette" ? null : "palette"),
    "Keyboard map": () => st().setUi({ helpOpen: !st().ui.helpOpen }),

    // Layout
    // Workspaces: each keeps the layout it was left in; its own key again starts it over.
    "Workspace: Arrange": () => applyWorkspace("arrange"),
    "Workspace: Edit": () => applyWorkspace("edit"),
    "Workspace: Mix": () => applyWorkspace("mix"),
    "Workspace: Sound design": () => applyWorkspace("sound"),
    "Hide / show side panes": () => applyLayout("focus"),
    "Reset layout": () => applyLayout("reset"),
    "Maximise / restore the editor area": () => {
      toggleMaximizeEditor(() => st().ui, st().setUi, DEFAULT_UI.bottomHeight);
      requestAnimationFrame(() => focusArea(st().ui.bottomTab));
    },
    "Swap the side panes (browser ⇄ log)": toggleDock,
  });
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
  void st().seek(stepBarIn(meterRuns(p?.time_signature ?? [4, 4], p?.meter_changes), currentBeat(), dir));
}

/** The tempo last sent, so held keys keep counting before the project comes back. */
let pendingTempo: { bpm: number; at: number } | null = null;

function tempoBy(delta: number) {
  const p = st().project;
  if (!p) return;
  const now = performance.now();
  const here = tempoAt(p, currentBeat());
  const from = pendingTempo && now - pendingTempo.at < 600 ? pendingTempo.bpm : here.bpm;
  const bpm = nudgeTempo(from, delta);
  if (bpm === from) return;
  pendingTempo = { bpm, at: now };
  run(tempoCommand(bpm, here.bpmFrom));
}
