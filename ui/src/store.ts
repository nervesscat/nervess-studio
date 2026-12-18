import { create } from "zustand";
import { api } from "./api/client";
import type { Beats, Command, DeviceInfoWithPresets, Id, IoStatus, Metronome, Project, TransportState } from "./api/types";
import { beatsPerBar, playheadAt, type SnapId } from "./lib/time";
import { isThemeId, type ThemeId } from "./layout/theme";
import { share } from "./lib/share";
import { wakeFrames } from "./components/ticker";
import { isWorkspaceId, loadWorkspaces, projectKey, type WorkspaceId } from "./layout/workspaces";
import { drawerForPanes, isNarrowWindow, readPaneLayout, readStoredLayout, withWidePanes, type PaneLayout, type SidePaneId } from "./layout/panes";

export type BottomTab = "pianoroll" | "mixer" | "rack" | "presets" | "taste" | "input" | "controllers" | "midimon" | "routing";

/** Layout and editing preferences; kept in localStorage per browser. */
export interface UiState {
  bottomTab: BottomTab;
  bottomOpen: boolean;
  browserOpen: boolean;
  logOpen: boolean;
  /** The agent panel (above the action log) unfolded. */
  agentOpen: boolean;
  /** Pane sizes in px. */
  browserWidth: number;
  logWidth: number;
  bottomHeight: number;
  /** Snap grid of the playlist (and the default for editors). */
  snap: SnapId;
  /** The shortcut cheat sheet. */
  helpOpen: boolean;
  /** Colour theme (layout/theme.ts). */
  theme: ThemeId;
  /** Group tracks folded shut in the playlist. */
  collapsedGroups: Id[];
  /** The workspace showing (layout/workspaces.ts); each keeps its own layout, per project. */
  workspace: WorkspaceId;
  /** Tracks whose automation lanes the playlist shows. */
  automationOpen: Id[];
}

export const DEFAULT_UI: UiState = {
  bottomTab: "pianoroll",
  bottomOpen: true,
  browserOpen: true,
  logOpen: true,
  agentOpen: true,
  browserWidth: 230,
  logWidth: 260,
  bottomHeight: 300,
  snap: "auto",
  helpOpen: false,
  theme: "graphite",
  collapsedGroups: [],
  workspace: "arrange",
  automationOpen: [],
};

const UI_KEY = "nervess.ui.v1";

function loadUi(): UiState {
  try {
    const raw = globalThis.localStorage?.getItem(UI_KEY);
    if (raw) {
      const ui: UiState = { ...DEFAULT_UI, ...JSON.parse(raw), helpOpen: false };
      if (!isWorkspaceId(ui.workspace)) ui.workspace = DEFAULT_UI.workspace;
      if (!isThemeId(ui.theme)) ui.theme = DEFAULT_UI.theme;
      return ui;
    }
  } catch {
    /* no storage (tests, private mode) */
  }
  return { ...DEFAULT_UI };
}

/** The UI save as this or another page last wrote it, if readable. */
export function savedUi(): Partial<UiState> | null {
  try {
    const raw = globalThis.localStorage?.getItem(UI_KEY);
    if (raw) {
      const v: unknown = JSON.parse(raw);
      if (v && typeof v === "object") return v as Partial<UiState>;
    }
  } catch {
    /* unreadable: none */
  }
  return null;
}

/** The wide pane layout as this or another page last saved it, if readable. */
export function savedWidePanes(): PaneLayout | null {
  return readPaneLayout(savedUi());
}

/**
 * Saves the UI. A narrow window's own pane flags are its wide layout too, but another page may
 * have changed the wide layout more recently: when only other settings change, the stored wide
 * pane flags are kept in the save, from the UI save or (if it names another workspace) from this
 * workspace's stored layout. Explicit layout commands pass `wideChanged`.
 */
function saveUi(ui: UiState, wideChanged: boolean, projectPath: string | null | undefined) {
  try {
    let out = ui;
    if (isNarrowWindow() && !wideChanged) {
      const saved = savedUi();
      const savedWs = saved && isWorkspaceId(saved.workspace) ? saved.workspace : DEFAULT_UI.workspace;
      let stored = saved && savedWs === ui.workspace ? readPaneLayout(saved) : null;
      if (!stored) {
        const ws = loadWorkspaces(projectKey(projectPath));
        const layouts = ws?.layouts && typeof ws.layouts === "object" ? (ws.layouts as Record<string, unknown>) : null;
        const layout = readStoredLayout(layouts?.[ui.workspace]);
        if (layout) stored = { browserOpen: layout.browserOpen, logOpen: layout.logOpen };
      }
      if (stored) out = withWidePanes(ui, true, stored);
    }
    globalThis.localStorage?.setItem(UI_KEY, JSON.stringify(out));
  } catch {
    /* ignore */
  }
}

const now = () => (typeof performance !== "undefined" ? performance.now() : Date.now());

/** A burst of seeks (held Ctrl+Arrow, typing positions) logs once, where it landed. */
export const SEEK_LOG_MS = 400;
let seekTimer: ReturnType<typeof setTimeout> | undefined;
/** The loop button's toggles, one after another (see `toggleLoop`). */
let loopQueue: Promise<void> = Promise.resolve();

/** Resolves once the project in the store passes `check`, or after `ms` (the change never came). */
function projectShows(get: () => StudioState, check: (p: Project) => boolean, ms = 1000): Promise<void> {
  return new Promise((resolve) => {
    const started = Date.now();
    const look = () => {
      const p = get().project;
      if ((p && check(p)) || Date.now() - started >= ms) resolve();
      else setTimeout(look, 10);
    };
    look();
  });
}
/** The record button's toggles, one after another (see `toggleRecord`). */
let recordQueue: Promise<void> = Promise.resolve();

export interface Transport extends TransportState {
  /** now() of the last report, to extrapolate the playhead between reports. */
  at: number;
}

/** The computer keyboard as piano (lib/keyboardPiano.ts): off by default, not persisted. */
export interface PianoKeysState {
  on: boolean;
  /** Octave of the A key (C4 = MIDI 60). */
  octave: number;
  /** 0..1. */
  velocity: number;
}

export interface StudioState {
  project: Project | null;
  devices: DeviceInfoWithPresets[];
  connected: boolean;
  /** Selection, shared by the panels. */
  selectedTrack: Id | null;
  selectedClip: Id | null;
  selectedDevice: Id | null;
  /** Clips selected in the playlist (selectedClip is the primary one). */
  selectedClips: Id[];
  error: string | null;
  transport: Transport;
  /** The last loop region, so the loop button can switch it off and back on. */
  lastLoop: [Beats, Beats] | null;
  ui: UiState;
  /** The narrow window's transient side-pane drawer (over the centre), never saved. */
  drawer: SidePaneId | null;
  /** Live input and recording; null until known, or when the studio has no IO (older server). */
  io: IoStatus | null;
  /** Whether the studio has `/api/io`: null until asked. IO controls hide when false. */
  ioAvailable: boolean | null;
  pianoKeys: PianoKeysState;
  /** The modal file dialog, if one is open. */
  dialog: "open" | "saveAs" | "saveTemplate" | "export" | "palette" | "unsaved" | "versions" | "start" | "info" | "media" | "audio" | null;

  setProject: (p: Project) => void;
  setDevices: (d: DeviceInfoWithPresets[]) => void;
  setConnected: (c: boolean) => void;
  setError: (e: string | null) => void;
  select: (
    s: Partial<Pick<StudioState, "selectedTrack" | "selectedClip" | "selectedDevice" | "selectedClips">>,
  ) => void;
  /** Sends commands to the studio as one undo step; the new project arrives over the socket. */
  run: (...commands: Command[]) => Promise<number[][]>;
  /** Freezes (renders, then plays the render) or unfreezes a track; one undo step either way. */
  freezeTrack: (track: Id, on: boolean) => Promise<void>;
  undo: () => Promise<void>;
  redo: () => Promise<void>;
  /** Logs a taste event (audition, solo, preset browse...). Fire and forget. */
  note: (what: string, detail?: unknown) => void;

  // Transport
  setTransport: (t: TransportState) => void;
  play: () => Promise<void>;
  /** Stops; stopping while stopped returns to the start. */
  stop: () => Promise<void>;
  togglePlay: () => Promise<void>;
  seek: (beats: Beats) => Promise<void>;
  /** Switches the loop region off, or back on (the last one, else the first 4 bars). */
  toggleLoop: () => Promise<void>;
  /** Starts recording on the armed tracks, or stops and lands it (count-in counts as recording). */
  toggleRecord: () => Promise<void>;
  /** Switches the project's metronome on / off (a `set_metronome` command). */
  toggleMetronome: () => Promise<void>;
  /** Changes some of the project's metronome settings (one `set_metronome`). */
  setMetronome: (patch: Partial<Metronome>) => Promise<void>;

  // Live input
  setIo: (s: IoStatus | null) => void;
  /** Asks the studio for its IO status; marks IO unavailable when it has none. */
  loadIo: () => Promise<void>;
  /** Runs an IO call that replies with the new status, and applies it. */
  ioCall: (call: () => Promise<IoStatus>) => Promise<void>;
  setPianoKeys: (patch: Partial<PianoKeysState>) => void;

  // Layout
  setUi: (patch: Partial<UiState>) => void;
  /** Applies a workspace/layout change: sets the wide pane flags and, narrow, its drawer. */
  setLayout: (patch: Partial<UiState>) => void;
  /** Sets the narrow transient drawer directly (Shell on resize, workspace loads). */
  setDrawer: (drawer: SidePaneId | null) => void;
  /** Toggles a side pane: its transient drawer narrow, its wide layout flag wide. */
  togglePane: (pane: SidePaneId) => void;
  /** Opens a side pane: its transient drawer narrow, its wide layout flag wide. */
  showPane: (pane: SidePaneId) => void;
  /** Shows a bottom tab; asking for the tab already shown hides the bottom area (FL-style F-keys). */
  toggleBottom: (tab: BottomTab) => void;
  /** Selects a clip and opens it in the piano roll. */
  openClip: (clip: Id) => void;

  // Files
  setDialog: (d: StudioState["dialog"]) => void;
  /** Saves to the project's file, or opens "save as" when it has none. */
  saveProject: () => Promise<void>;
}

/**
 * Devices added without a name get their display name ("Poly", not "synth.poly"): the model
 * falls back to the kind, which is what the playlist, mixer and rack would show.
 */
export function withDeviceNames(commands: Command[], devices: readonly { kind: string; name: string }[]): Command[] {
  return commands.map((c) =>
    (c.type === "set_instrument" || c.type === "add_effect") && c.name == null && typeof c.kind === "string"
      ? { ...c, name: devices.find((d) => d.kind === c.kind)?.name ?? null }
      : c,
  );
}

export const useStudio = create<StudioState>((set, get) => {
  const fail = (e: unknown) => set({ error: e instanceof Error ? e.message : String(e) });
  const transportCall = async (action: "play" | "stop" | "seek" | "toggle", beats?: number) => {
    try {
      const r = await api.transport(action, beats);
      if (r && typeof r.playing === "boolean" && typeof r.position_beats === "number") {
        get().setTransport({ playing: r.playing, position_beats: r.position_beats });
      }
    } catch (e) {
      fail(e);
    }
  };

  return {
    project: null,
    devices: [],
    connected: false,
    selectedTrack: null,
    selectedClip: null,
    selectedDevice: null,
    selectedClips: [],
    error: null,
    transport: { playing: false, position_beats: 0, at: 0, counting_in: false },
    io: null,
    ioAvailable: null,
    pianoKeys: { on: false, octave: 4, velocity: 0.8 },
    lastLoop: null,
    ui: loadUi(),
    drawer: null,
    dialog: null,

    setProject: (project) => {
      const s = get();
      // Drop selections that no longer exist.
      const clipIds = new Set(project.clips.map((c) => c.id));
      const trackIds = new Set(project.tracks.map((t) => t.id));
      // Unchanged tracks, clips and devices keep their objects: memoized rows skip their render.
      project = share(s.project, project);
      set({
        project,
        lastLoop: project.loop_region ?? s.lastLoop,
        selectedClip: s.selectedClip !== null && clipIds.has(s.selectedClip) ? s.selectedClip : null,
        selectedClips: s.selectedClips.filter((id) => clipIds.has(id)),
        selectedTrack: s.selectedTrack !== null && trackIds.has(s.selectedTrack) ? s.selectedTrack : null,
      });
    },
    setDevices: (devices) => set({ devices }),
    setConnected: (connected) => set({ connected }),
    setError: (error) => set({ error }),
    select: (s) => {
      const before = get();
      set(s);
      // Hardware controller knobs follow the selected device (and a track alone, its first one).
      const { selectedTrack: track, selectedDevice: device, ioAvailable } = get();
      if (ioAvailable && (device !== before.selectedDevice || (s.selectedTrack !== undefined && track !== before.selectedTrack)))
        api.io.focus(track, device).catch(() => {});
    },
    run: async (...commands) => {
      if (commands.length === 0) return [];
      try {
        const r = await api.execute(withDeviceNames(commands, get().devices));
        set({ error: null });
        return r.outcomes.map((o) => o.created);
      } catch (e) {
        fail(e);
        return [];
      }
    },
    freezeTrack: async (track, on) => {
      try {
        await (on ? api.freezeTrack(track) : api.unfreezeTrack(track));
        set({ error: null });
      } catch (e) {
        fail(e);
      }
    },
    undo: async () => {
      try {
        await api.undo();
      } catch (e) {
        fail(e);
      }
    },
    redo: async () => {
      try {
        await api.redo();
      } catch (e) {
        fail(e);
      }
    },
    note: (what, detail = null) => {
      api.event(what, detail).catch(() => {});
    },

    setTransport: (t) => {
      const s = get().transport;
      const counting = t.counting_in ?? false;
      // A position report while it plays on: the clock moves, the store does not (no selector
      // runs, no render). Starting, stopping and counting in still go through the store.
      if (t.playing && s.playing && counting === (s.counting_in ?? false)) {
        clock.position_beats = t.position_beats;
        clock.at = now();
        wakeFrames();
        return;
      }
      set({ transport: { ...s, ...t, counting_in: counting, at: now() } });
    },
    // Play and stop are logged by the studio when the transport really changes, not here.
    play: () => {
      set((s) => ({ transport: { ...s.transport, playing: true, at: now() } }));
      return transportCall("play");
    },
    stop: () => {
      const s = get();
      const back = !s.transport.playing;
      // The position while it played lives in the clock, so start from the newest one.
      const at = transportNow();
      set({ transport: { ...at, playing: false, at: now(), ...(back ? { position_beats: 0 } : {}) } });
      return back ? transportCall("seek", 0) : transportCall("stop");
    },
    togglePlay: () => (get().transport.playing ? get().stop() : get().play()),
    seek: (beats) => {
      const b = Math.max(0, beats);
      clearTimeout(seekTimer);
      seekTimer = setTimeout(() => get().note("seek", { beats: b }), SEEK_LOG_MS);
      set((s) => ({ transport: { ...s.transport, position_beats: b, at: now() } }));
      return transportCall("seek", b);
    },
    // One toggle at a time, each after the project shows the last one's change: a quick
    // Ctrl+L, Ctrl+L used to read the loop before the first change came back, so both turned
    // it on.
    toggleLoop: () => {
      const next = loopQueue.then(async () => {
        const { project, lastLoop, run, note } = get();
        if (!project) return;
        const region: [number, number] | null = project.loop_region
          ? null
          : (lastLoop ?? [0, beatsPerBar(project.time_signature) * 4]);
        note("loop", { enabled: region !== null, region: region ?? project.loop_region });
        await run({ type: "set_loop_region", region });
        await projectShows(get, (p) => (p.loop_region === null) === (region === null));
      });
      loopQueue = next.catch(() => {});
      return next;
    },
    setDialog: (dialog) => set({ dialog }),
    saveProject: async () => {
      const { project, setError } = get();
      if (project?.file && !project.file.path) {
        set({ dialog: "saveAs" });
        return;
      }
      try {
        await api.files.save();
        setError(null);
      } catch (e) {
        // No file yet (409): ask where to save it.
        if (String(e).includes("save-as")) set({ dialog: "saveAs" });
        else setError(`Save failed: ${e instanceof Error ? e.message : e}`);
      }
    },
    // One toggle at a time, each reading the state the last one left: a quick second press
    // (Ctrl+R twice) used to see "idle" while the first start was still on its way, send a
    // second start (refused) and leave the studio recording.
    toggleRecord: () => {
      const next = recordQueue.then(async () => {
        const { io, ioAvailable, setIo } = get();
        if (!ioAvailable || !io) return;
        try {
          if (io.state === "idle") setIo(await api.io.record());
          else setIo((await api.io.stop()).status);
          set({ error: null });
        } catch (e) {
          fail(e);
        }
      });
      recordQueue = next.catch(() => {});
      return next;
    },
    toggleMetronome: () => {
      const m = get().project?.metronome;
      return m ? get().setMetronome({ enabled: !m.enabled }) : Promise.resolve();
    },
    setMetronome: async (patch) => {
      const m = get().project?.metronome;
      if (!m) return;
      await get().run({ type: "set_metronome", metronome: { ...m, ...patch } });
    },

    setIo: (io) => set(io ? { io, ioAvailable: true } : { io: null }),
    loadIo: async () => {
      try {
        set({ io: await api.io.status(), ioAvailable: true });
      } catch {
        // An older studio (404) or no IO: the UI works without it.
        set({ io: null, ioAvailable: false });
      }
    },
    ioCall: async (call) => {
      try {
        get().setIo(await call());
        set({ error: null });
      } catch (e) {
        fail(e);
      }
    },
    setPianoKeys: (patch) => set((s) => ({ pianoKeys: { ...s.pianoKeys, ...patch } })),

    setUi: (patch) => {
      const ui = { ...get().ui, ...patch };
      set({ ui });
      saveUi(ui, "browserOpen" in patch || "logOpen" in patch, get().project?.file?.path);
    },
    setLayout: (patch) => {
      const wideChanged = "browserOpen" in patch || "logOpen" in patch;
      const ui = { ...get().ui, ...patch };
      set({ ui });
      saveUi(ui, wideChanged, get().project?.file?.path);
      if (wideChanged && isNarrowWindow()) {
        const drawer = drawerForPanes(ui);
        if (get().drawer !== drawer) set({ drawer });
      }
    },
    setDrawer: (drawer) => {
      if (get().drawer !== drawer) set({ drawer });
    },
    togglePane: (pane) => {
      if (isNarrowWindow()) {
        set({ drawer: get().drawer === pane ? null : pane });
        return;
      }
      if (pane === "browser") get().setUi({ browserOpen: !get().ui.browserOpen });
      else get().setUi({ logOpen: !get().ui.logOpen });
    },
    showPane: (pane) => {
      if (isNarrowWindow()) {
        if (get().drawer !== pane) set({ drawer: pane });
        return;
      }
      if (pane === "browser") {
        if (!get().ui.browserOpen) get().setUi({ browserOpen: true });
      } else if (!get().ui.logOpen) get().setUi({ logOpen: true });
    },
    toggleBottom: (tab) => {
      const { ui, setUi } = get();
      if (ui.bottomOpen && ui.bottomTab === tab) setUi({ bottomOpen: false });
      else setUi({ bottomOpen: true, bottomTab: tab });
    },
    openClip: (clip) => {
      const c = get().project?.clips.find((x) => x.id === clip);
      set({ selectedClip: clip, selectedClips: [clip], selectedTrack: c?.track ?? get().selectedTrack });
      get().setUi({ bottomOpen: true, bottomTab: "pianoroll" });
    },
  };
});

// Playheads and the position display settle while stopped: any transport change (play, stop,
// seek, a report) draws them again.
useStudio.subscribe((s, prev) => {
  if (s.transport !== prev.transport) wakeFrames();
});

/** The latest position report while playing (newer than the store's when `at` is later). */
const clock = { position_beats: 0, at: -Infinity };

/** The transport as last reported: the store's, or the clock's newer report while it plays. */
export function transportNow() {
  const t = useStudio.getState().transport;
  return t.playing && clock.at > t.at ? { ...t, position_beats: clock.position_beats, at: clock.at } : t;
}

/** The playhead now, extrapolated between transport reports (call it from animation frames). */
export function currentBeat(): number {
  const project = useStudio.getState().project;
  return playheadAt(transportNow(), now(), project?.tempo_bpm ?? 120, project?.loop_region);
}
