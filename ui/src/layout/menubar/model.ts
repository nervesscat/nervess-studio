// The top menu bar's model: File / Edit / View / Insert / Track / Transport / Help. Pure.
// An item names a shortcut by its label, so a menu item does exactly what its key does, shows
// the key the person has bound, and greys out when nothing answers to that label (a panel that
// is not mounted). A few items with no key run an action of their own.

import { isItem, SEPARATOR, tidyEntries, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { HELP_LINKS, manualUrl } from "./help";
import { undoText } from "../../lib/undoLabel";
import { twinHint } from "../../lib/recent";
import { TABS } from "../BottomArea";

/** A shortcut as the bar needs it: what it is called, its keys in effect, and how to run it. */
export interface MenuShortcut {
  label: string;
  keys: string[];
  run: () => void;
}

/** What the menus show as checked or enabled. */
export interface MenuState {
  playing: boolean;
  loop: boolean;
  metronome: boolean;
  recording: boolean;
  browserOpen: boolean;
  logOpen: boolean;
  bottomOpen: boolean;
  bottomTab: string;
  /** The workspace showing (Arrange, Edit, Mix, Sound design). */
  workspace?: string;
  hasProject: boolean;
  hasTrack: boolean;
  /** The agent panel showing, the playlist following the playhead, the selected track muted / soloed. */
  agentOpen?: boolean;
  follow?: boolean;
  muted?: boolean;
  soloed?: boolean;
  dirty: boolean;
  /** The session has a step to undo / redo (Edit greys the item out otherwise). */
  canUndo?: boolean;
  canRedo?: boolean;
  /** What the step undo would undo / redo would redo is called, if the studio says ("Set track volume"). */
  undoLabel?: string | null;
  redoLabel?: string | null;
  /** Recent projects, newest first (File menu). */
  recent: { name: string; path: string }[];
}

/** Actions with no shortcut of their own. */
export interface MenuActions {
  addTrack: (kind: "instrument" | "audio" | "return" | "group") => void;
  deleteTrack: () => void;
  openDocs: () => void;
  /** Opens an address outside the studio (a manual page). */
  openUrl?: (url: string) => void;
  about?: () => void;
  openRecent: (path: string) => void;
  exportMidi: () => void;
  /** Downloads the project as a .dawproject (Bitwig, Studio One, Cubase). */
  exportDawProject: () => void;
  /** Downloads the MIDI clips as a MusicXML score. */
  exportScore: (compressed?: boolean) => void;
  /** File's sheets with no key: save as template, unsaved work and autosave. */
  saveTemplate: () => void;
  unsavedWork: () => void;
  audioFiles: () => void;
  previousVersions: () => void;
  startPage: () => void;
  /** Looks in the plugin folders again, for plugins installed since the studio started. */
  rescanPlugins: () => void;
  projectInfo: () => void;
  saveCopy: () => void;
  revert: () => void;
  /** Help → Show welcome screen again (where the welcome overlay is mounted). */
  showWelcome?: () => void;
}

export interface TopMenu {
  id: string;
  label: string;
  /** The letter underlined for Alt+letter. Where focus is, a panel's own Alt shortcut for the same
   * letter wins (MenuBar), so a menu letter never takes a panel's key. */
  mnemonic: string;
  items: MenuEntry[];
}

type Spec = string | typeof SEPARATOR | MenuItem | false | null | undefined;

/** Turns a shortcut label into an item: its key on the right, disabled if nobody answers. */
export function shortcutItem(
  shortcuts: readonly MenuShortcut[],
  label: string,
  format: (combo: string) => string,
  extra: Partial<MenuItem> = {},
): MenuItem {
  const s = shortcuts.find((d) => d.label === label);
  const text = extra.label ?? label;
  if (!s) return { ...extra, label: text, disabled: true };
  return { keys: s.keys[0] ? format(s.keys[0]) : undefined, run: s.run, ...extra, label: text };
}

const PASTE = "Paste clips at the playhead (onto the selected track)";
/** The Edit menu's clip edits, and what each is called in the piano roll. */
const EDITS: readonly [clips: string, notes: string][] = [
  ["Cut clips", "Cut notes"],
  ["Copy clips", "Copy notes"],
  [PASTE, "Paste at the cursor"],
  ["Duplicate clips after themselves", "Duplicate after the selection"],
  ["Delete clips", "Delete notes"],
  ["Select all clips", "Select all notes"],
];
const NEED_CLIPS = ["Cut clips", "Copy clips", "Duplicate clips after themselves", "Delete clips", "Split selected clips at the playhead", "Join the selected clips of a track"];
const RENAME = "Rename the selected clip or track";

/** What there is to act on: a menu item that needs what is not there shows greyed. */
export interface Present {
  clips: boolean;
  copiedClips: boolean;
  copiedNotes: boolean;
  /** The selected track is a group, or in one. */
  group: boolean;
  markers: boolean;
  /** The playhead is in a section (a marker and something after it). */
  section: boolean;
}
const ALL: Present = { clips: true, copiedClips: true, copiedNotes: true, group: true, markers: true, section: true };
const NEEDS: readonly [keyof Present, string[]][] = [
  ["clips", ["Select all clips"]],
  ["copiedClips", [PASTE]],
  ["copiedNotes", ["Paste at the cursor"]],
  ["group", ["Ungroup: dissolve a group, or take a track out of one", "Fold / unfold the selected group"]],
  ["markers", ["Previous marker", "Next marker"]],
  ["section", ["Loop the section at the playhead"]],
];

/**
 * The shortcuts as the Edit menu means them: while the piano roll is in use, Cut, Copy, Delete and
 * the like are its notes', as its keys are; what needs something that is not there is left out
 * (and shows greyed).
 */
export function editShortcuts(all: readonly MenuShortcut[], area: string | null, clipSelected: boolean, trackSelected = false, present: Present = ALL): MenuShortcut[] {
  const of = new Map(all.map((s) => [s.label, s]));
  for (const [what, labels] of NEEDS) if (!present[what]) for (const label of labels) of.delete(label);
  for (const label of NEED_CLIPS) if (!clipSelected) of.delete(label);
  if (!clipSelected && !trackSelected) of.delete(RENAME);
  if (area === "pianoroll")
    for (const [clips, notes] of EDITS) {
      const s = of.get(notes);
      if (s) of.set(clips, { ...s, label: clips });
      else if (notes === "Paste at the cursor" && !present.copiedNotes) of.delete(clips);
    }
  return [...of.values()];
}

/** The menus, for the shortcuts registered right now and the studio's state. */
export function buildMenus(
  shortcuts: readonly MenuShortcut[],
  state: MenuState,
  actions: MenuActions,
  format: (combo: string) => string = (c) => c,
): TopMenu[] {
  const sc = (label: string, extra: Partial<MenuItem> = {}) => shortcutItem(shortcuts, label, format, extra);
  const list = (specs: Spec[]): MenuEntry[] =>
    tidyEntries(specs.map((s) => (typeof s === "string" && s !== SEPARATOR ? sc(s) : s)));
  const noProject = !state.hasProject;
  const noTrack = !state.hasTrack;
  const tab = (label: string, id: string, text: string) =>
    sc(label, { label: text, checked: state.bottomOpen && state.bottomTab === id });

  return [
    {
      id: "file",
      label: "File",
      mnemonic: "F",
      items: list([
        sc("New project", { label: "New project" }),
        "Open project…",
        state.recent.length > 0 && SEPARATOR,
        state.recent.length > 0 && { label: "Recent projects", disabled: true },
        ...state.recent.slice(0, 8).map((r): MenuItem => ({ label: r.name, keys: twinHint(r, state.recent), run: () => actions.openRecent(r.path) })),
        SEPARATOR,
        sc("Save project", { label: state.dirty ? "Save project ●" : "Save project", disabled: noProject }),
        "Save as…",
        { label: "Save as template…", disabled: noProject, run: actions.saveTemplate },
        { label: "Audio files (missing, relink)…", disabled: noProject, run: actions.audioFiles },
        { label: "Previous versions…", disabled: noProject, run: actions.previousVersions },
        { label: "Project info and notes…", disabled: noProject, run: actions.projectInfo },
        { label: "Save a copy…", disabled: noProject, run: actions.saveCopy },
        { label: "Revert to saved", disabled: noProject, run: actions.revert },
        { label: "Unsaved work and autosave…", run: actions.unsavedWork },
        { label: "Start page…", run: actions.startPage },
        SEPARATOR,
        "Import MIDI, audio or DAWproject…",
        "Export…",
        { label: "Export MIDI", disabled: noProject, run: actions.exportMidi },
        { label: "Export DAWproject (Bitwig, Studio One, Cubase)", disabled: noProject, run: actions.exportDawProject },
        { label: "Export score (MusicXML)", disabled: noProject, run: () => actions.exportScore() },
        { label: "Export score (compressed MXL)", disabled: noProject, run: () => actions.exportScore(true) },
        SEPARATOR,
        { label: "Look for new plugins", run: actions.rescanPlugins },
        "Preferences…",
      ]),
    },
    {
      id: "edit",
      label: "Edit",
      mnemonic: "E",
      items: list([
        sc("Undo", { label: undoText("Undo", state.undoLabel), disabled: state.canUndo === false }),
        sc("Redo", { label: undoText("Redo", state.redoLabel), disabled: state.canRedo === false }),
        "Undo history",
        SEPARATOR,
        sc("Cut clips", { label: "Cut" }),
        sc("Copy clips", { label: "Copy" }),
        sc("Paste clips at the playhead (onto the selected track)", { label: "Paste" }),
        sc("Duplicate clips after themselves", { label: "Duplicate" }),
        sc("Delete clips", { label: "Delete", danger: true }),
        SEPARATOR,
        sc("Select all clips", { label: "Select all" }),
        sc("Split selected clips at the playhead", { label: "Split at playhead" }),
        sc("Join the selected clips of a track", { label: "Join clips" }),
        sc(RENAME, { label: "Rename…" }),
        SEPARATOR,
        sc("Search devices and presets", { label: "Find device or preset…" }),
        "Command palette",
      ]),
    },
    {
      id: "view",
      label: "View",
      mnemonic: "V",
      items: list([
        sc("Focus playlist", { label: "Playlist" }),
        ...TABS.map((t) => tab(t.shortcut ?? t.label, t.id, t.label)),
        SEPARATOR,
        sc("Browser", { checked: state.browserOpen }),
        sc("Action log", { checked: state.logOpen }),
        sc("Agent panel", { checked: state.agentOpen }),
        sc("Hide / show side panes", { label: "Hide / show side panes" }),
        sc("Focus the next panel", { label: "Next panel" }),
        sc("Focus the previous panel", { label: "Previous panel" }),
        SEPARATOR,
        sc("Workspace: Arrange", { checked: state.workspace === "arrange" }),
        sc("Workspace: Edit", { checked: state.workspace === "edit" }),
        sc("Workspace: Mix", { checked: state.workspace === "mix" }),
        sc("Workspace: Sound design", { checked: state.workspace === "sound" }),
        sc("Maximise / restore the editor area", { label: "Maximise editor area" }),
        sc("Swap the side panes (browser ⇄ log)", { label: "Swap side panes" }),
        sc("Reset layout", { label: "Reset layout" }),
        SEPARATOR,
        sc("Zoom in"),
        sc("Zoom out"),
        sc("Zoom to fit"),
        sc("Follow playhead on / off", { label: "Follow playhead", checked: state.follow }),
        SEPARATOR,
        sc("Next colour theme", { label: "Next colour theme" }),
      ]),
    },
    {
      id: "insert",
      label: "Insert",
      mnemonic: "I",
      items: list([
        { label: "Instrument track", disabled: noProject, run: () => actions.addTrack("instrument") },
        { label: "Audio track", disabled: noProject, run: () => actions.addTrack("audio") },
        { label: "Return bus", disabled: noProject, run: () => actions.addTrack("return") },
        { label: "Group track", disabled: noProject, run: () => actions.addTrack("group") },
        SEPARATOR,
        sc("Search devices and presets", { label: "Device or preset…" }),
        sc("Add a marker at the playhead", { label: "Marker at playhead" }),
        SEPARATOR,
        sc("Insert time: a gap the loop's length at its start (else a bar at the playhead)", { label: "Insert time" }),
        sc("Duplicate time: repeat the loop region (else the section) after itself", { label: "Duplicate time" }),
        sc("Remove time: the loop region (else the section at the playhead)", { label: "Remove time", danger: true }),
      ]),
    },
    {
      id: "track",
      label: "Track",
      mnemonic: "K",
      items: list([
        sc("Duplicate the selected track (devices, clips and mixer)", { label: "Duplicate track", disabled: noTrack }),
        sc("Group the selected track (or the selected clips' tracks)", { label: "Group", disabled: noTrack }),
        sc("Ungroup: dissolve a group, or take a track out of one", { label: "Ungroup", disabled: noTrack }),
        sc("Fold / unfold the selected group", { label: "Fold / unfold group", disabled: noTrack }),
        SEPARATOR,
        sc("Mute selected track", { label: "Mute", checked: state.muted, disabled: noTrack }),
        sc("Solo selected track", { label: "Solo", checked: state.soloed, disabled: noTrack }),
        SEPARATOR,
        sc("Previous track"),
        sc("Next track"),
        SEPARATOR,
        { label: "Delete track…", danger: true, disabled: noTrack, run: actions.deleteTrack },
      ]),
    },
    {
      id: "transport",
      label: "Transport",
      mnemonic: "R",
      items: list([
        sc("Play / stop", { label: state.playing ? "Stop" : "Play" }),
        "Go to start",
        "Go to the song end",
        sc("Playhead back one bar", { label: "Back one bar" }),
        sc("Playhead forward one bar", { label: "Forward one bar" }),
        SEPARATOR,
        sc("Loop on / off", { label: "Loop", checked: state.loop }),
        sc("Metronome on / off", { label: "Metronome", checked: state.metronome }),
        sc("Record / stop recording", { label: state.recording ? "Stop recording" : "Record", checked: state.recording }),
        SEPARATOR,
        sc("Previous marker"),
        sc("Next marker"),
        sc("Loop the section at the playhead", { label: "Loop section at playhead" }),
        SEPARATOR,
        "Tap tempo",
        sc("Tempo +1 BPM"),
        sc("Tempo −1 BPM"),
      ]),
    },
    {
      id: "help",
      label: "Help",
      mnemonic: "H",
      items: list([
        sc("Keyboard map", { label: "Keyboard map" }),
        sc("Command palette", { label: "Find any action…" }),
        actions.showWelcome && { label: "Show welcome screen again", run: actions.showWelcome },
        SEPARATOR,
        "Ask the agent…",
        sc("Connect an agent…", { label: "Connect an agent (MCP)…" }),
        { label: "Documentation", run: actions.openDocs },
        SEPARATOR,
        ...HELP_LINKS.map((l): MenuItem | null => (actions.openUrl ? { label: l.label, run: () => actions.openUrl?.(manualUrl(l.page)) } : null)),
        SEPARATOR,
        actions.about && { label: "About nervess studio", run: actions.about },
      ]),
    },
  ];
}

/** The items only the menus have: what no shortcut runs (Export MIDI, Start page…), to be found by name as well. */
export function ownItems(menus: readonly TopMenu[], shortcuts: readonly MenuShortcut[]): { menu: string; label: string; run: () => void }[] {
  const keyed = new Set(shortcuts.map((s) => s.run));
  return menus.flatMap((m) =>
    m.items.flatMap((i) => (isItem(i) && i.run && !i.disabled && !keyed.has(i.run) ? [{ menu: m.label, label: i.label, run: i.run }] : [])),
  );
}

/** The menu `dir` steps from `id`, wrapping (ArrowLeft / ArrowRight across the bar). */
export function stepMenu(menus: readonly TopMenu[], id: string, dir: 1 | -1): string {
  const i = menus.findIndex((m) => m.id === id);
  const n = menus.length;
  return menus[(((i < 0 ? 0 : i) + dir) % n + n) % n].id;
}

/** The menu an Alt+letter opens, if any. */
export function menuForMnemonic(menus: readonly TopMenu[], key: string): string | null {
  const k = key.toLowerCase();
  return menus.find((m) => m.mnemonic.toLowerCase() === k)?.id ?? null;
}
