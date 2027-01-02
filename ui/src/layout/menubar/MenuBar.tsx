import { rescanPlugins } from "../../lib/rescanPlugins";
import { useEffect, useRef, useState } from "react";
import { closeContextMenu, openContextMenu, useContextMenu } from "../../overlays/ContextMenu/menu";
import { api } from "../../api/client";
import type { FileEntry } from "../../api/types";
import { download, fileSafe } from "../../lib/files";
import { toast } from "../../overlays/toasts";
import { showWelcome } from "../../overlays/Welcome/seen";
import { formatCombo, listShortcuts, onShortcutsChange, shortcutFor } from "../../shortcuts";
import { useShallow } from "zustand/react/shallow";
import { useStudio } from "../../store";
import { focusArea, lastArea } from "../focus";
import { buildMenus, editShortcuts, menuForMnemonic, ownItems, stepMenu, type MenuActions, type MenuShortcut, type MenuState, type Present, type TopMenu } from "./model";
import { copied } from "../../lib/copied";
import { songEnd } from "../../panels/Playlist/geometry";
import { sectionAt } from "../../panels/Playlist/markers";
import { About, openAbout } from "./About";
import "./menubar.css";
import { askConfirm, askText } from "../../overlays/questions";
import { leaveSong } from "../../panels/Transport/actions";
import { deleteTrackAsk } from "../../lib/deleteTrack";

const DOCS = "https://github.com/nervesscat/nervess-studio#readme";

/** The desktop shell draws native menus that do the same; the page then hides its own bar. */
export const inDesktopShell = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** Every registered shortcut by label (the innermost registration wins a shared label). */
function currentShortcuts(): MenuShortcut[] {
  const out = new Map<string, MenuShortcut>();
  for (const { def } of listShortcuts()) {
    const keys = Array.isArray(def.keys) ? def.keys : [def.keys];
    out.set(def.label, { label: def.label, keys, run: () => def.run(new KeyboardEvent("keydown")) });
  }
  return editShortcuts([...out.values()], lastArea(), useStudio.getState().selectedClips.length > 0, useStudio.getState().selectedTrack !== null, present());
}

/** What the song has right now for the menus to act on. */
function present(): Present {
  const { project: p, selectedTrack, transport } = useStudio.getState();
  const clips = p?.clips ?? [];
  const markers = p?.markers ?? [];
  const track = p?.tracks.find((t) => t.id === selectedTrack);
  return {
    clips: clips.length > 0,
    copiedClips: copied.clips > 0,
    copiedNotes: copied.notes > 0,
    group: track?.kind === "group" || track?.group != null,
    markers: markers.length > 0,
    section: !!sectionAt(markers, transport.position_beats, songEnd(clips, p?.loop_region ?? null)),
  };
}

const st = () => useStudio.getState();
const fail = (e: unknown) => st().setError(e instanceof Error ? e.message : String(e));

const actions: MenuActions = {
  addTrack: async (kind) => {
    const s = st();
    const at = s.project ? s.project.tracks.findIndex((t) => t.id === s.selectedTrack) : -1;
    const created = await s.run({ type: "add_track", name: "", kind, color: null, index: at >= 0 ? at + 1 : null });
    const id = created[0]?.[0];
    if (id !== undefined) {
      st().select({ selectedTrack: id });
      focusArea("playlist");
    }
  },
  deleteTrack: async () => {
    const s = st();
    const track = s.project?.tracks.find((t) => t.id === s.selectedTrack);
    if (!track) return;
    const { text, hint } = deleteTrackAsk(track);
    if (await askConfirm(text, "Delete", { hint, danger: true })) void s.run({ type: "remove_track", track: track.id });
  },
  openDocs: () => void window.open(DOCS, "_blank", "noopener"),
  openUrl: (url) => void window.open(url, "_blank", "noopener"),
  about: openAbout,
  openRecent: async (path) => {
    if (await leaveSong()) void api.files.open(path).catch(fail);
  },
  saveTemplate: () => st().setDialog("saveTemplate"),
  unsavedWork: () => st().setDialog("unsaved"),
  audioFiles: () => st().setDialog("media"),
  previousVersions: () => st().setDialog("versions"),
  startPage: () => st().setDialog("start"),
  rescanPlugins: () => void rescanPlugins(),
  projectInfo: () => st().setDialog("info"),
  saveCopy: async () => {
    await askText("Save a copy as", `${st().project?.name ?? "Untitled"} copy`, "Save", "A name goes in the projects folder; a full path goes where it says", async (name) => {
      const { path } = await api.files.saveCopy(name.trim());
      st().note("project_copy_save", { path });
      toast(`Copy saved: ${path}`, "info");
    });
  },
  revert: async () => {
    const p = st().project;
    if (!p?.file?.path) return fail(new Error("The project has no saved file to go back to."));
    if (p.file.dirty && !(await askConfirm(`Drop the changes since “${p.name}” was last saved?`, "Revert", { hint: "They are autosaved first.", danger: true }))) return;
    await api.files.revert().catch(fail);
  },
  showWelcome,
  exportMidi: async () => {
    try {
      download(await api.exportMidi(), `${fileSafe(st().project?.name ?? "")}.mid`);
    } catch (e) {
      fail(e);
    }
  },
  exportDawProject: async () => {
    try {
      download(await api.exportDawProject(), `${fileSafe(st().project?.name ?? "")}.dawproject`);
      st().note("dawproject_export", null);
    } catch (e) {
      fail(e);
    }
  },
  exportScore: async (compressed = false) => {
    try {
      const ext = compressed ? "mxl" : "musicxml";
      download(await api.exportMusicXml({ compressed }), `${fileSafe(st().project?.name ?? "")}.${ext}`);
      st().note("musicxml_export", null);
    } catch (e) {
      fail(e);
    }
  },
};

const menuState = (s: ReturnType<typeof st>): Omit<MenuState, "recent"> => ({
  playing: s.transport.playing,
  loop: !!s.project?.loop_region,
  metronome: !!s.project?.metronome?.enabled,
  recording: s.io?.state === "recording" || s.io?.state === "count_in",
  browserOpen: s.ui.browserOpen,
  logOpen: s.ui.logOpen,
  bottomOpen: s.ui.bottomOpen,
  bottomTab: s.ui.bottomTab,
  workspace: s.ui.workspace,
  hasProject: !!s.project,
  hasTrack: !!s.project?.tracks.some((t) => t.id === s.selectedTrack),
  agentOpen: s.ui.logOpen && s.ui.agentOpen,
  follow: s.ui.follow,
  muted: !!s.project?.tracks.some((t) => t.id === s.selectedTrack && t.mute),
  soloed: !!s.project?.tracks.some((t) => t.id === s.selectedTrack && t.solo),
  dirty: !!s.project?.file?.dirty,
  // Unknown (an older studio) counts as possible: the key works and says so if not.
  canUndo: s.project?.can_undo !== false,
  canRedo: s.project?.can_redo !== false,
  undoLabel: s.project?.undo_label ?? null,
  redoLabel: s.project?.redo_label ?? null,
});

/** What only the menus offer, for the command palette. */
export const menuOnly = () => {
  const shortcuts = currentShortcuts();
  return ownItems(buildMenus(shortcuts, { ...menuState(st()), recent: [] }, actions), shortcuts);
};

/**
 * File / Edit / View / Insert / Track / Transport / Help across the top of the window. Click a
 * title (or Alt+its letter) to open it; while one is open, hovering another title or ArrowLeft /
 * ArrowRight moves along the bar. Items are the studio's own shortcuts by label.
 */
export function MenuBar() {
  const [open, setOpen] = useState<string | null>(null);
  const [, setVersion] = useState(0);
  const titles = useRef<Record<string, HTMLButtonElement | null>>({});
  const menuOpen = useContextMenu((s) => s.menu !== null);

  const state = useStudio(useShallow(menuState));
  // The recent list, re-read whenever another project file opens or one is saved.
  const [recent, setRecent] = useState<FileEntry[]>([]);
  const file = useStudio((s) => s.project?.file?.path ?? null);
  useEffect(() => {
    api.files.recent().then(setRecent, () => setRecent([]));
  }, [file]);
  const stateRef = useRef({ ...state, recent });
  stateRef.current = { ...state, recent };
  const menus = (): TopMenu[] => buildMenus(currentShortcuts(), stateRef.current, actions, formatCombo);

  // A panel mounting or a rebinding changes what the menus offer.
  useEffect(() => onShortcutsChange(() => setVersion((v) => v + 1)), []);
  // The context menu closed (an item ran, Escape, a click outside): nothing is open any more.
  useEffect(() => {
    if (!menuOpen) setOpen(null);
  }, [menuOpen]);

  const show = (id: string) => {
    const el = titles.current[id];
    const menu = menus().find((m) => m.id === id);
    if (!el || !menu) return;
    const r = el.getBoundingClientRect();
    // Opening one menu replaces the other: the host remounts on a new menu.
    openContextMenu(r.left, r.bottom, menu.items);
    setOpen(id);
  };

  const openRef = useRef(open);
  openRef.current = open;
  // Alt pressed and released on its own focuses the bar (and again leaves it), as on desktop
  // apps; Escape goes back to where focus was.
  const before = useRef<HTMLElement | null>(null);
  useEffect(() => {
    let altAlone = false;
    const titleList = () => Object.values(titles.current).filter((b): b is HTMLButtonElement => !!b);
    const inBar = () => document.activeElement instanceof HTMLElement && document.activeElement.classList.contains("menubar-title");
    const leave = () => {
      const b = before.current;
      before.current = null;
      if (b?.isConnected) b.focus({ preventScroll: true });
      else (document.activeElement as HTMLElement | null)?.blur();
    };
    const onUp = (e: KeyboardEvent) => {
      if (e.key !== "Alt" || !altAlone) return;
      altAlone = false;
      if (openRef.current) return;
      e.preventDefault();
      if (inBar()) return leave();
      before.current = document.activeElement as HTMLElement | null;
      titleList()[0]?.focus();
    };
    const onDown = () => (altAlone = false);
    window.addEventListener("keyup", onUp, true);
    window.addEventListener("pointerdown", onDown, true);
    const onKey = (e: KeyboardEvent) => {
      altAlone = e.key === "Alt" && !e.repeat;
      const cur = openRef.current;
      // Focus on a title, no menu open: the arrows move along the bar, Escape leaves it.
      if (!cur && inBar()) {
        const list = titleList();
        const i = list.indexOf(document.activeElement as HTMLButtonElement);
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          e.preventDefault();
          e.stopImmediatePropagation();
          list[(i + (e.key === "ArrowRight" ? 1 : -1) + list.length) % list.length]?.focus();
          return;
        }
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopImmediatePropagation();
          return leave();
        }
      }
      // Along the bar while a menu is open. Capture phase, registered before the menu's own
      // listener, so this runs first; the bar's menus have no submenus for the arrows to enter.
      if (cur && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
        e.preventDefault();
        e.stopImmediatePropagation();
        show(stepMenu(menus(), cur, e.key === "ArrowRight" ? 1 : -1));
        return;
      }
      // Alt+letter opens a menu (Alt alone with no other modifier).
      if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.key.length === 1 && !e.repeat) {
        const id = menuForMnemonic(menus(), e.code.startsWith("Key") ? e.code.slice(3) : e.key);
        if (!id) return;
        // A key the focused panel binds wins over the menu's letter: Alt+H is Humanise in the
        // piano roll, Alt+R ripple in the playlist.
        if (!cur && shortcutFor(e)) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        if (cur === id) closeContextMenu();
        else show(id);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("keyup", onUp, true);
      window.removeEventListener("pointerdown", onDown, true);
    };
  }, []);

  return (
    <>
      <nav className="menubar" role="menubar" aria-label="Main menu">
        {menus().map((m) => (
          <button
            key={m.id}
            ref={(el) => {
              titles.current[m.id] = el;
            }}
            type="button"
            role="menuitem"
            aria-haspopup="menu"
            aria-expanded={open === m.id}
            className={`menubar-title${open === m.id ? " is-open" : ""}`}
            title={`${m.label} (Alt+${m.mnemonic})`}
            // Pointer-down opens, like a native bar; the menu's outside-click handler has already
            // closed any open one by the time this runs.
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              e.preventDefault();
              if (open === m.id) {
                closeContextMenu();
                setOpen(null);
              } else show(m.id);
            }}
            onPointerEnter={() => open && open !== m.id && show(m.id)}
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " " || e.key === "ArrowDown") {
                e.preventDefault();
                show(m.id);
              }
            }}
          >
            <Mnemonic label={m.label} letter={m.mnemonic} />
          </button>
        ))}
      </nav>
      <About />
    </>
  );
}

/** The label with its Alt letter underlined. */
function Mnemonic({ label, letter }: { label: string; letter: string }) {
  const i = label.toLowerCase().indexOf(letter.toLowerCase());
  if (i < 0) return <>{label}</>;
  return (
    <>
      {label.slice(0, i)}
      <u>{label[i]}</u>
      {label.slice(i + 1)}
    </>
  );
}
