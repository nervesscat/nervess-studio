import { describe, expect, it, vi } from "vitest";
import { isItem, type MenuItem } from "../../overlays/ContextMenu/menu";
import { globalShortcuts } from "../../shortcuts/global";
import { TABS } from "../BottomArea";
import { buildMenus, editShortcuts, menuForMnemonic, ownItems, stepMenu, type MenuActions, type MenuShortcut, type MenuState } from "./model";

const state: MenuState = {
  playing: false,
  loop: true,
  metronome: false,
  recording: false,
  browserOpen: true,
  logOpen: false,
  bottomOpen: true,
  bottomTab: "mixer",
  hasProject: true,
  hasTrack: false,
  dirty: false,
  canUndo: true,
  canRedo: false,
  recent: [{ name: "Neon Drive", path: "/p/neon.nervess" }],
};
const actions: MenuActions = {
  addTrack: vi.fn(),
  deleteTrack: vi.fn(),
  openDocs: vi.fn(),
  openRecent: vi.fn(),
  exportMidi: vi.fn(),
  exportDawProject: vi.fn(),
  exportScore: vi.fn(),
  saveTemplate: vi.fn(),
  unsavedWork: vi.fn(),
  audioFiles: vi.fn(),
  previousVersions: vi.fn(),
  startPage: vi.fn(),
  rescanPlugins: vi.fn(),
  projectInfo: vi.fn(),
  saveCopy: vi.fn(),
  revert: vi.fn(),
};
const fromGlobal = (): MenuShortcut[] =>
  globalShortcuts().map((d) => ({ label: d.label, keys: Array.isArray(d.keys) ? d.keys : [d.keys], run: vi.fn() }));
const item = (menus: ReturnType<typeof buildMenus>, menu: string, label: string) =>
  menus.find((m) => m.id === menu)!.items.filter(isItem).find((i) => i.label === label) as MenuItem;

describe("menu bar", () => {
  it("has the seven menus in order, with distinct Alt letters", () => {
    const menus = buildMenus(fromGlobal(), state, actions);
    expect(menus.map((m) => m.label)).toEqual(["File", "Edit", "View", "Insert", "Track", "Transport", "Help"]);
    expect(new Set(menus.map((m) => m.mnemonic)).size).toBe(7);
    for (const m of menus) expect(m.label.toLowerCase()).toContain(m.mnemonic.toLowerCase());
  });

  it("marks what is on: Follow, Mute, Solo and the agent panel", () => {
    const keys = [...fromGlobal(), ...["Follow playhead on / off", "Mute selected track", "Solo selected track"].map((label) => ({ label, keys: [], run: vi.fn() }))];
    const on = buildMenus(keys, { ...state, hasTrack: true, follow: true, muted: true, soloed: false, agentOpen: true }, actions);
    expect(item(on, "view", "Follow playhead").checked).toBe(true);
    expect(item(on, "view", "Agent panel").checked).toBe(true);
    expect(item(on, "track", "Mute").checked).toBe(true);
    expect(item(on, "track", "Solo").checked).toBe(false);
  });

  it("lists what only the menus have, for the command palette", () => {
    const keys = fromGlobal();
    const own = ownItems(buildMenus(keys, { ...state, recent: [] }, actions), keys);
    const labels = own.map((i) => i.label);
    for (const l of ["Export MIDI", "Save as template…", "Previous versions…", "Start page…"]) expect(labels).toContain(l);
    for (const l of ["Save project", "Recent projects", "Undo"]) expect(labels).not.toContain(l);
    // No track is selected: nothing to delete.
    expect(labels).not.toContain("Delete track…");
  });

  it("exports the score as plain MusicXML or as the compressed .mxl", () => {
    const menus = buildMenus(fromGlobal(), state, actions);
    item(menus, "file", "Export score (MusicXML)").run!();
    expect(actions.exportScore).toHaveBeenLastCalledWith();
    item(menus, "file", "Export score (compressed MXL)").run!();
    expect(actions.exportScore).toHaveBeenLastCalledWith(true);
  });

  it("names every global shortcut it uses by a label that exists", () => {
    // Items built from global shortcuts must be enabled when the global ones are all there.
    const menus = buildMenus(fromGlobal(), state, actions);
    const file = menus.find((m) => m.id === "file")!.items.filter(isItem);
    // Preferences… is registered by its sheet, not with the global keys.
    expect(file.filter((i) => i.disabled).map((i) => i.label)).toEqual(["Recent projects", "Preferences…"]);
    expect(item(menus, "transport", "Play").keys).toBe("Space");
    expect(item(menus, "edit", "Undo").disabled).toBeFalsy();
    // Nothing to redo: greyed out, as the transport's redo button is.
    expect(item(menus, "edit", "Redo").disabled).toBe(true);
  });

  it("means notes by Delete and Copy while the piano roll is in use, and greys what needs a clip", () => {
    const s = (label: string): MenuShortcut => ({ label, keys: ["X"], run: vi.fn() });
    const all = ["Delete clips", "Delete notes", "Select all clips", "Select all notes", "Rename the selected clip or track"].map(s);
    const edit = (area: string | null, clips: boolean, track = false) => buildMenus(editShortcuts(all, area, clips, track), state, actions);
    item(edit("pianoroll", true), "edit", "Delete").run!();
    expect(all[1].run).toHaveBeenCalledTimes(1);
    expect(all[0].run).not.toHaveBeenCalled();
    item(edit("playlist", true), "edit", "Delete").run!();
    expect(all[0].run).toHaveBeenCalledTimes(1);
    expect(item(edit("playlist", false), "edit", "Delete").disabled).toBe(true);
    expect(item(edit("playlist", false), "edit", "Rename…").disabled).toBe(true);
    expect(item(edit("playlist", false, true), "edit", "Rename…").disabled).toBeFalsy();
    expect(item(edit("playlist", false), "edit", "Select all").disabled).toBeFalsy();
  });

  it("greys what has nothing to act on", () => {
    const s = (label: string): MenuShortcut => ({ label, keys: ["X"], run: vi.fn() });
    const paste = "Paste clips at the playhead (onto the selected track)";
    const all = [paste, "Paste at the cursor", "Select all clips", "Next marker", "Loop the section at the playhead", "Fold / unfold the selected group"].map(s);
    const nothing = { clips: false, copiedClips: false, copiedNotes: false, group: false, markers: false, section: false };
    const menus = (area: string, has: Partial<typeof nothing>) => buildMenus(editShortcuts(all, area, false, true, { ...nothing, ...has }), { ...state, hasTrack: true }, actions);
    const off = (area: string, has: Partial<typeof nothing>, menu: string, label: string) => item(menus(area, has), menu, label).disabled ?? false;
    expect(off("playlist", {}, "edit", "Paste")).toBe(true);
    expect(off("playlist", { copiedClips: true }, "edit", "Paste")).toBe(false);
    // In the piano roll Paste is the notes': clips copied do not turn it on.
    expect(off("pianoroll", { copiedClips: true }, "edit", "Paste")).toBe(true);
    expect(off("pianoroll", { copiedNotes: true }, "edit", "Paste")).toBe(false);
    expect(off("playlist", {}, "edit", "Select all")).toBe(true);
    expect(off("playlist", {}, "track", "Fold / unfold group")).toBe(true);
    expect(off("playlist", { group: true }, "track", "Fold / unfold group")).toBe(false);
    expect(off("playlist", {}, "transport", "Next marker")).toBe(true);
    expect(off("playlist", { markers: true }, "transport", "Loop section at playhead")).toBe(true);
    expect(off("playlist", { section: true }, "transport", "Loop section at playhead")).toBe(false);
  });

  it("names the step undo and redo would make", () => {
    const menus = buildMenus(fromGlobal(), { ...state, undoLabel: "Set track volume", redoLabel: null }, actions);
    expect(item(menus, "edit", "Undo volume change").disabled).toBeFalsy();
    expect(item(menus, "edit", "Redo").disabled).toBe(true);
    const none = buildMenus(fromGlobal(), { ...state, canUndo: false, undoLabel: null }, actions);
    expect(item(none, "edit", "Undo").disabled).toBe(true);
  });

  it("runs the shortcut an item names", () => {
    const shortcuts = fromGlobal();
    const menus = buildMenus(shortcuts, state, actions);
    item(menus, "file", "Save as…").run!();
    expect(shortcuts.find((s) => s.label === "Save as…")!.run).toHaveBeenCalled();
  });

  it("greys out what no mounted panel answers to, and track items with no track", () => {
    const menus = buildMenus(fromGlobal(), state, actions);
    expect(item(menus, "edit", "Copy").disabled).toBe(true); // the playlist is not mounted
    expect(item(menus, "track", "Delete track…").disabled).toBe(true);
  });

  it("checks toggles from the studio's state", () => {
    const menus = buildMenus(fromGlobal(), state, actions);
    expect(item(menus, "transport", "Loop").checked).toBe(true);
    expect(item(menus, "view", "Mixer").checked).toBe(true);
    expect(item(menus, "view", "Piano roll").checked).toBe(false);
    expect(item(menus, "view", "Action log").checked).toBe(false);
  });

  it("lists every editor tab in View, as the tabs are named", () => {
    const menus = buildMenus(fromGlobal(), state, actions);
    for (const tab of TABS) expect(item(menus, "view", tab.label).disabled, tab.label).toBeFalsy();
    expect(item(menus, "view", "Agent panel").disabled).toBeFalsy();
  });

  it("opens a recent project", () => {
    item(buildMenus(fromGlobal(), state, actions), "file", "Neon Drive").run!();
    expect(actions.openRecent).toHaveBeenCalledWith("/p/neon.nervess");
  });

  it("adds tracks through the actions", () => {
    const menus = buildMenus(fromGlobal(), state, actions);
    item(menus, "insert", "Return bus").run!();
    expect(actions.addTrack).toHaveBeenCalledWith("return");
  });

  it("steps along the bar and finds menus by letter", () => {
    const menus = buildMenus([], state, actions);
    expect(stepMenu(menus, "file", -1)).toBe("help");
    expect(stepMenu(menus, "help", 1)).toBe("file");
    expect(menuForMnemonic(menus, "k")).toBe("track");
    expect(menuForMnemonic(menus, "z")).toBeNull();
  });
});
