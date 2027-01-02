// The keymap: every registered shortcut's static data (keys, label, group, flags), one table per
// registration. The components attach their `run` handlers by label with `bindKeys`, so this file
// is the one source of truth for the keys; docs/manual/shortcuts.md is generated from it
// (`keymapMarkdown`, kept in sync by keymapDoc.test.ts). Labels name the action in a person's
// own bindings ("global:Undo"), so never rename one lightly.

import { GLOBAL, type Shortcut } from "./registry";

export interface KeyDef {
  /** One combo or several ("Ctrl+Shift+Z", "Ctrl+Y"). */
  readonly keys: string | readonly string[];
  readonly label: string;
  /** Overrides the table's group. */
  readonly group?: string;
  readonly inInputs?: boolean;
  readonly repeat?: boolean;
  /** Extra words for the manual only (Markdown), after the label. */
  readonly doc?: string;
}

export interface KeyTable {
  readonly scope: string;
  /** The default group of its defs (the keyboard map's heading). */
  readonly group?: string;
  /** The manual's heading for defs with no group (the keyboard map then lists them by scope). */
  readonly docGroup?: string;
  readonly defs: readonly KeyDef[];
}

type LabelOf<T extends KeyTable> = T["defs"][number]["label"];
export type Handlers<T extends KeyTable> = Record<LabelOf<T>, (e: KeyboardEvent) => void>;

/** The table's shortcuts with their handlers, in table order. Every label needs a handler. */
export function bindKeys<T extends KeyTable>(table: T, handlers: Handlers<T>): Shortcut[] {
  const runs = handlers as Record<string, (e: KeyboardEvent) => void>;
  return table.defs.map((d) => {
    const run = runs[d.label];
    if (!run) throw new Error(`no handler for the shortcut "${table.scope}:${d.label}"`);
    const s: Shortcut = { keys: typeof d.keys === "string" ? d.keys : [...d.keys], label: d.label, run };
    const group = d.group ?? table.group;
    if (group !== undefined) s.group = group;
    if (d.inInputs) s.inInputs = true;
    if (d.repeat) s.repeat = true;
    return s;
  });
}

/** The studio-wide keys (FL / Ableton habits); registered by the app (shortcuts/global.ts). */
export const GLOBAL_KEYS = {
  scope: GLOBAL,
  defs: [
    // Transport
    { keys: "Space", label: "Play / stop", group: "Transport" },
    { keys: "Home", label: "Go to start", group: "Transport" },
    { keys: "End", label: "Go to the song end", group: "Transport" },
    { keys: "Ctrl+ArrowLeft", label: "Playhead back one bar", group: "Transport", repeat: true },
    { keys: "Ctrl+ArrowRight", label: "Playhead forward one bar", group: "Transport", repeat: true },
    { keys: "Ctrl+L", label: "Loop on / off", group: "Transport" },
    { keys: ["Shift+R", "*", "Ctrl+R"], label: "Record / stop recording", group: "Transport", doc: "(see [Recording](recording.md))" },
    { keys: "Shift+Alt+R", label: "Capture MIDI (what was just played)", group: "Transport" },
    { keys: "Ctrl+M", label: "Metronome on / off", group: "Transport" },
    { keys: "Ctrl+ArrowUp", label: "Tempo +1 BPM", group: "Transport", repeat: true },
    { keys: "Ctrl+ArrowDown", label: "Tempo −1 BPM", group: "Transport", repeat: true },
    { keys: "Ctrl+Shift+ArrowUp", label: "Tempo +0.1 BPM", group: "Transport", repeat: true },
    { keys: "Ctrl+Shift+ArrowDown", label: "Tempo −0.1 BPM", group: "Transport", repeat: true },

    // Edit
    { keys: "Ctrl+Z", label: "Undo", group: "Edit", doc: "(a drag under way first)", repeat: true },
    { keys: ["Ctrl+Shift+Z", "Ctrl+Y"], label: "Redo", group: "Edit", repeat: true },
    { keys: "Escape", label: "Close sheet / clear selection", group: "Edit", doc: "(a drag under way first, then the open dialog or keyboard map, then the clip selection)" },
    { keys: ["Shift+F10", "ContextMenu"], label: "Open the menu of the focused item", group: "Edit" },

    // File
    // Browsers keep Ctrl+N for a new window; Ctrl+Alt+N always reaches the studio.
    {
      keys: ["Ctrl+N", "Ctrl+Alt+N"],
      label: "New project",
      group: "File",
      doc: "(browsers usually keep Ctrl+N for a new window; Ctrl+Alt+N always reaches the studio)",
    },
    { keys: "Ctrl+O", label: "Open project…", group: "File", inInputs: true },
    { keys: "Ctrl+S", label: "Save project", group: "File", inInputs: true },
    { keys: "Ctrl+Shift+S", label: "Save as…", group: "File", inInputs: true },
    { keys: "Ctrl+I", label: "Import MIDI, audio or DAWproject…", group: "File", inInputs: true },
    { keys: "Ctrl+Shift+E", label: "Export…", group: "File", inInputs: true },

    // View (FL's F-keys)
    { keys: "F5", label: "Focus playlist", group: "View" },
    { keys: "Ctrl+F6", label: "Focus the next panel", group: "View", inInputs: true },
    { keys: "Ctrl+Shift+F6", label: "Focus the previous panel", group: "View", inInputs: true },
    { keys: "Ctrl+Alt+T", label: "Next colour theme", group: "View" },
    { keys: ["F6", "Alt+3"], label: "Device rack", group: "View", doc: "(again: hide the editor area)" },
    { keys: ["F7", "Alt+1"], label: "Piano roll", group: "View", doc: "(again: hide the editor area)" },
    { keys: "Alt+4", label: "Presets", group: "View", doc: "(again: hide the editor area)" },
    { keys: "Alt+9", label: "Taste profile", group: "View", doc: "(again: hide the editor area)" },
    { keys: "Alt+0", label: "Routing", group: "View", doc: "(again: hide the editor area)" },
    { keys: ["F8", "Ctrl+B"], label: "Browser", group: "View", doc: "on / off" },
    { keys: ["F9", "Alt+2"], label: "Mixer", group: "View", doc: "(again: hide the editor area)" },
    { keys: "Alt+M", label: "Meters", group: "View", doc: "(again: hide the editor area)" },
    { keys: ["F10", "Ctrl+Shift+L"], label: "Action log", group: "View", doc: "on / off" },
    { keys: "Alt+5", label: "Agent panel", group: "View", doc: "(again: fold it)" },
    { keys: "Alt+6", label: "Input (MIDI, audio, mappings)", group: "View", doc: "(again: hide the editor area)" },
    { keys: "Alt+7", label: "Controllers (scripts, test, what the knobs control)", group: "View", doc: "(again: hide the editor area)" },
    { keys: "Alt+8", label: "MIDI monitor", group: "View", doc: "(again: hide the editor area)" },
    { keys: "Ctrl+F", label: "Search devices and presets", group: "View", inInputs: true, doc: "(opens the browser)" },
    { keys: ["Ctrl+K", "Ctrl+Shift+P"], label: "Command palette", group: "View", inInputs: true },
    { keys: ["F1", "?"], label: "Keyboard map", group: "View" },

    // Layout
    { keys: "Ctrl+Alt+1", label: "Workspace: Arrange", group: "Layout" },
    { keys: "Ctrl+Alt+2", label: "Workspace: Edit", group: "Layout" },
    { keys: "Ctrl+Alt+3", label: "Workspace: Mix", group: "Layout" },
    { keys: "Ctrl+Alt+4", label: "Workspace: Sound design", group: "Layout" },
    { keys: "Ctrl+Shift+F", label: "Hide / show side panes", group: "Layout" },
    { keys: "Ctrl+Alt+0", label: "Reset layout", group: "Layout" },
    { keys: "Ctrl+Shift+Enter", label: "Maximise / restore the editor area", group: "Layout" },
    { keys: "Ctrl+Alt+S", label: "Swap the side panes (browser ⇄ log)", group: "Layout" },
  ],
} as const satisfies KeyTable;

/** Registered by the transport bar (panels/Transport). */
export const TRANSPORT_KEYS = {
  scope: GLOBAL,
  group: "Transport",
  defs: [{ keys: "T", label: "Tap tempo" }],
} as const satisfies KeyTable;

/** Registered by the preferences sheet (overlays/Preferences). */
export const PREFERENCES_KEYS = {
  scope: GLOBAL,
  group: "File",
  defs: [{ keys: "Ctrl+,", label: "Preferences…", inInputs: true }],
} as const satisfies KeyTable;

/** Registered by the undo history sheet (overlays/UndoHistory). */
export const UNDO_HISTORY_KEYS = {
  scope: GLOBAL,
  group: "Edit",
  defs: [{ keys: "Ctrl+Alt+Z", label: "Undo history" }],
} as const satisfies KeyTable;

/** Registered by the ask-the-agent sheet (overlays/AskAgent). */
export const ASK_AGENT_KEYS = {
  scope: GLOBAL,
  group: "Edit",
  defs: [{ keys: "Ctrl+Shift+A", label: "Ask the agent…", inInputs: true, doc: "(a note to the agent's inbox)" }],
} as const satisfies KeyTable;

/** Registered by the connect-an-agent sheet (overlays/ConnectAgent). */
export const CONNECT_AGENT_KEYS = {
  scope: GLOBAL,
  group: "Help",
  defs: [{ keys: "Ctrl+Alt+A", label: "Connect an agent…" }],
} as const satisfies KeyTable;

export const PLAYLIST_KEYS = {
  scope: "playlist",
  group: "Playlist",
  defs: [
    { keys: ["Delete", "Backspace"], label: "Delete clips" },
    { keys: "Ctrl+D", label: "Duplicate clips after themselves" },
    { keys: "Ctrl+C", label: "Copy clips" },
    { keys: "Ctrl+X", label: "Cut clips" },
    { keys: "Ctrl+V", label: "Paste clips at the playhead (onto the selected track)" },
    { keys: "Ctrl+A", label: "Select all clips" },
    { keys: "ArrowLeft", label: "Nudge clips left", repeat: true },
    { keys: "ArrowRight", label: "Nudge clips right", repeat: true },
    { keys: "Enter", label: "Open clip in piano roll" },
    { keys: ["=", "+"], label: "Zoom in", repeat: true },
    { keys: "-", label: "Zoom out", repeat: true },
    { keys: "Ctrl+0", label: "Zoom to fit" },
    { keys: "F", label: "Follow playhead on / off" },
    { keys: "Alt+R", label: "Ripple editing on / off" },
    { keys: "Shift+T", label: "Take lanes of the selected clips: show / hide" },
    { keys: "Ctrl+L", label: "Loop the selected clips (else loop on / off)" },
    { keys: ["Insert", "N"], label: "New clip at the playhead (on the selected track)" },
    { keys: "Ctrl+E", label: "Split selected clips at the playhead" },
    { keys: "Ctrl+J", label: "Join the selected clips of a track" },
    { keys: "F2", label: "Rename the selected clip or track" },
    { keys: "ArrowUp", label: "Previous track", repeat: true },
    { keys: "ArrowDown", label: "Next track", repeat: true },
    { keys: "Ctrl+G", label: "Group the selected track (or the selected clips' tracks)", group: "Tracks" },
    { keys: "Ctrl+Shift+G", label: "Ungroup: dissolve a group, or take a track out of one", group: "Tracks" },
    { keys: "Alt+G", label: "Fold / unfold the selected group", group: "Tracks" },
    { keys: "Ctrl+Alt+D", label: "Duplicate the selected track (devices, clips and mixer)", group: "Tracks" },
    { keys: "A", label: "Show / hide the selected track's automation", group: "Tracks" },
    { keys: "M", label: "Mute selected track" },
    { keys: "S", label: "Solo selected track" },
    { keys: "Alt+T", label: "Add a marker at the playhead", group: "Markers" },
    { keys: "Ctrl+Insert", label: "Insert time: a gap the loop's length at its start (else a bar at the playhead)", group: "Time" },
    { keys: "Ctrl+Delete", label: "Remove time: the loop region (else the section at the playhead)", group: "Time" },
    { keys: "Ctrl+Shift+D", label: "Duplicate time: repeat the loop region (else the section) after itself", group: "Time" },
    { keys: "[", label: "Previous marker", group: "Markers", repeat: true },
    { keys: "]", label: "Next marker", group: "Markers", repeat: true },
    { keys: "Alt+L", label: "Loop the section at the playhead", group: "Markers" },
  ],
} as const satisfies KeyTable;

export const PIANOROLL_KEYS = {
  scope: "pianoroll",
  group: "Piano roll",
  defs: [
    { keys: ["Delete", "Backspace"], label: "Delete notes" },
    { keys: "Ctrl+A", label: "Select all notes" },
    { keys: "Ctrl+I", label: "Invert note selection" },
    { keys: "Ctrl+C", label: "Copy notes" },
    { keys: "Ctrl+X", label: "Cut notes" },
    { keys: "Ctrl+V", label: "Paste at the cursor" },
    { keys: "Ctrl+D", label: "Duplicate after the selection" },
    { keys: "Ctrl+L", label: "Loop the selected notes (or the clip)" },
    { keys: "Q", label: "Quantise starts" },
    { keys: "Shift+Q", label: "Quantise starts and ends" },
    { keys: "Alt+Q", label: "Quantise…" },
    { keys: "Alt+H", label: "Humanise…" },
    { keys: "G", label: "Glue touching notes of the same pitch" },
    { keys: "Ctrl+E", label: "Chop notes into grid-length pieces" },
    { keys: "ArrowUp", label: "Transpose up (a scale step when locked)", repeat: true },
    { keys: "ArrowDown", label: "Transpose down (a scale step when locked)", repeat: true },
    { keys: "Shift+ArrowUp", label: "Octave up", repeat: true },
    { keys: "Shift+ArrowDown", label: "Octave down", repeat: true },
    { keys: "ArrowLeft", label: "Nudge earlier", repeat: true },
    { keys: "ArrowRight", label: "Nudge later", repeat: true },
    { keys: "Alt+ArrowLeft", label: "Nudge earlier by a tick", repeat: true },
    { keys: "Alt+ArrowRight", label: "Nudge later by a tick", repeat: true },
    { keys: "Shift+ArrowLeft", label: "Shorten by a grid step", repeat: true },
    { keys: "Shift+ArrowRight", label: "Lengthen by a grid step", repeat: true },
    { keys: "Alt+ArrowUp", label: "Velocity up 5%", repeat: true },
    { keys: "Alt+ArrowDown", label: "Velocity down 5%", repeat: true },
    { keys: "]", label: "Select the next note", repeat: true },
    { keys: "[", label: "Select the previous note", repeat: true },
    { keys: "F", label: "Zoom to fit the selection (or the notes)" },
    { keys: "Escape", label: "Cancel the gesture in progress, else deselect notes" },
    { keys: "Shift+M", label: "Mute / unmute notes" },
    // The tools (panels/PianoRoll/toolset.ts): one key each.
    { keys: "B", label: "Draw tool" },
    { keys: "P", label: "Paint tool" },
    { keys: "V", label: "Select tool" },
    { keys: "C", label: "Slice tool" },
    { keys: "U", label: "Glue tool" },
    { keys: "T", label: "Mute tool" },
  ],
} as const satisfies KeyTable;

/** Registered by the audio clip editor (panels/AudioClip), in the piano roll's place. */
export const AUDIO_CLIP_KEYS = {
  scope: "pianoroll",
  docGroup: "Audio clip editor",
  defs: [
    { keys: ["Delete", "Backspace"], label: "Delete envelope point" },
    { keys: "Escape", label: "Deselect envelope point" },
  ],
} as const satisfies KeyTable;

export const MIXER_KEYS = {
  scope: "mixer",
  group: "Mixer",
  defs: [
    { keys: "M", label: "Mute the selected track" },
    { keys: "S", label: "Solo the selected track" },
    { keys: "F2", label: "Rename the selected track" },
    { keys: "ArrowLeft", label: "Previous track", repeat: true },
    { keys: "ArrowRight", label: "Next track", repeat: true },
    { keys: "Shift+0", label: "Store the console as a new scene" },
    { keys: "ArrowUp", label: "Fader up 1 dB", repeat: true },
    { keys: "ArrowDown", label: "Fader down 1 dB", repeat: true },
    { keys: "Shift+ArrowUp", label: "Fader up 0.1 dB", repeat: true },
    { keys: "Shift+ArrowDown", label: "Fader down 0.1 dB", repeat: true },
    { keys: "0", label: "Fader to unity (0 dB)" },
    { keys: "A", label: "Arm the selected track" },
    { keys: "Shift+S", label: "Clear every solo" },
    { keys: "Shift+M", label: "Clear every mute" },
  ],
} as const satisfies KeyTable;

export const RACK_KEYS = {
  scope: "rack",
  group: "Device rack",
  defs: [
    { keys: "ArrowLeft", label: "Previous device", repeat: true },
    { keys: "ArrowRight", label: "Next device", repeat: true },
    { keys: "Alt+ArrowLeft", label: "Move the effect earlier" },
    { keys: "Alt+ArrowRight", label: "Move the effect later" },
    { keys: "B", label: "Bypass / enable the device" },
    { keys: "[", label: "Previous preset", repeat: true },
    { keys: "]", label: "Next preset", repeat: true },
  ],
} as const satisfies KeyTable;

/** Every table, in the manual's order. */
export const KEYMAP: readonly KeyTable[] = [
  GLOBAL_KEYS,
  TRANSPORT_KEYS,
  PREFERENCES_KEYS,
  UNDO_HISTORY_KEYS,
  ASK_AGENT_KEYS,
  CONNECT_AGENT_KEYS,
  PLAYLIST_KEYS,
  PIANOROLL_KEYS,
  AUDIO_CLIP_KEYS,
  MIXER_KEYS,
  RACK_KEYS,
];
