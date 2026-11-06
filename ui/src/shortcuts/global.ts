import type { Command } from "../api/types";
import { focusArea } from "../layout/focus";
import { layoutPatch, type LayoutPreset } from "../layout/presets";
import { applyWorkspace } from "../layout/workspaceController";
import { nextTheme } from "../layout/theme";
import { beatsPerBar } from "../lib/time";
import { newProject, openImport } from "../panels/Transport/actions";
import { currentBeat, useStudio, type BottomTab } from "../store";
import { GLOBAL_KEYS, bindKeys } from "./keymap";
import { nudgeTempo, songEndBeat, stepBar } from "./nudge";
import type { Shortcut } from "./registry";

const st = () => useStudio.getState();
const run = (cmd: Command) => void st().run(cmd);

/**
 * The studio-wide keys (FL / Ableton habits), their keys in keymap.ts. Panels add their own under
 * their scope, and a panel's key wins while it has focus (Ctrl+L in the playlist loops the
 * selected clips).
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

    // File
    "New project": () => void newProject(),
    "Open project…": () => st().setDialog("open"),
    "Save project": () => void st().saveProject(),
    "Save as…": () => st().setDialog("saveAs"),
    "Import MIDI or audio…": openImport,
    "Export audio (WAV)…": () => st().setDialog("export"),

    // View
    "Focus playlist": () => focusArea("playlist"),
    "Next colour theme": () => st().setUi({ theme: nextTheme(st().ui.theme) }),
    "Device rack": () => showTab("rack"),
    "Piano roll": () => showTab("pianoroll"),
    Presets: () => showTab("presets"),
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
    "Layout: arrange": () => applyWorkspace("arrange"),
    "Layout: edit": () => applyWorkspace("edit"),
    "Layout: mix": () => applyWorkspace("mix"),
    "Layout: sound design": () => applyWorkspace("sound"),
    "Hide / show side panes": () => applyLayout("focus"),
    "Reset layout": () => applyLayout("reset"),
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
