import { create } from "zustand";
import { track } from "./lib/settled";
import { api, isMissing } from "./api/client";
import type { Beats, Command, DeviceInfoWithPresets, Id, IoStatus, Metronome, Project, TransportState } from "./api/types";
import { beatsPerBar, playheadAt, type SnapId } from "./lib/time";
import { isThemeId, type ThemeId } from "./layout/theme";
import { nameDevices } from "./lib/deviceNames";
import { share } from "./lib/share";
import { tempoAt } from "./panels/Transport/clock";
import { ownerOf } from "./panels/DeviceRack/helpers";
import { recordHelp } from "./lib/recordHelp";
import { errorText, toast } from "./overlays/toasts";
import { wakeFrames } from "./components/ticker";
import { isWorkspaceId, type WorkspaceId } from "./layout/workspaces";

export type BottomTab = "pianoroll" | "mixer" | "meters" | "rack" | "presets" | "taste" | "input" | "controllers" | "midimon" | "routing";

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
  /** The playlist scrolls along with the playhead. */
  follow: boolean;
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
  follow: true,
};

/** A failed read of the live input is asked again after this. */
const IO_RETRY_MS = 2000;
let ioRetry: ReturnType<typeof setTimeout> | undefined;

const UI_KEY = "nervess.ui.v1";

function loadUi(): UiState {
  try {
    const raw = globalThis.localStorage?.getItem(UI_KEY);
    if (raw) {
      const ui: UiState = { ...DEFAULT_UI, ...JSON.parse(raw), helpOpen: false };
      if (!isWorkspaceId(ui.workspace)) ui.workspace = DEFAULT_UI.workspace;
      return isThemeId(ui.theme) ? ui : { ...ui, theme: DEFAULT_UI.theme };
    }
  } catch {
    /* no storage (tests, private mode) */
  }
  return { ...DEFAULT_UI };
}

function saveUi(ui: UiState) {
  try {
    globalThis.localStorage?.setItem(UI_KEY, JSON.stringify(ui));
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
  /** Counts up each time a track is picked, the one already selected too. */
  trackPicks: number;
  selectedClip: Id | null;
  selectedDevice: Id | null;
  /** Clips selected in the playlist (selectedClip is the primary one). */
  selectedClips: Id[];
  error: string | null;
  transport: Transport;
  /** The last loop region, so the loop button can switch it off and back on. */
  lastLoop: [Beats, Beats] | null;
  ui: UiState;
  /** Live input and recording; null until known, or when the studio has no IO (older server). */
  io: IoStatus | null;
  /** Whether the studio has `/api/io`: null until asked. IO controls hide when false. */
  ioAvailable: boolean | null;
  /** Why the live input could not be read, while it is asked again. */
  ioError: string | null;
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
  /** A `run` whose calls all make one undo step, for an edit that needs the ids it just created. */
  oneStep: () => StudioState["run"];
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
  /** Where the playhead was last sent (a key, a marker, a typed position): the playlist shows it. */
  sought: { beats: Beats } | null;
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

type Selected = Pick<StudioState, "selectedClip" | "selectedClips" | "selectedTrack">;

export const useStudio = create<StudioState>((set, get, store) => {
  /** The selection as it was before an edit took part of it away, until something else is selected. */
  let withdrawn: Selected | null = null;
  /** The clips selected before the ones now, oldest first. */
  let trail: Selected[] = [];
  let steppingBack = false;
  const fail = (e: unknown) => set({ error: e instanceof Error ? e.message : String(e) });
  // One call at a time, in the order they were made: sent side by side, an older seek could reach
  // the studio last and take the playhead back. Of seeks that wait only the newest is sent.
  type Call = { action: "play" | "stop" | "seek" | "toggle"; beats?: number };
  let calls: Call[] = [];
  let calling: Promise<void> | null = null;
  const sendCalls = async () => {
    for (let c = calls.shift(); c; c = calls.shift()) {
      try {
        const r = await api.transport(c.action, c.beats);
        // While more wait, the page is ahead of this answer.
        if (!calls.length && r && typeof r.playing === "boolean" && typeof r.position_beats === "number") {
          get().setTransport({ playing: r.playing, position_beats: r.position_beats });
        }
      } catch (e) {
        fail(e);
      }
    }
    calling = null;
  };
  const transportCall = (action: Call["action"], beats?: number) => {
    if (action === "seek" && calls.at(-1)?.action === "seek") calls = calls.slice(0, -1);
    calls.push({ action, beats });
    return (calling ??= sendCalls());
  };

  const execute = async (commands: Command[], gesture?: string) => {
    if (commands.length === 0) return [];
    try {
      const before = get().project?.revision;
      const r = await track(
        () => api.execute(withDeviceNames(commands, get().devices), gesture),
        () => get().project?.revision !== before,
        (check) => store.subscribe(check),
      );
      set({ error: null });
      return r.outcomes.map((o) => o.created);
    } catch (e) {
      fail(e);
      return [];
    }
  };

  return {
    project: null,
    sought: null,
    devices: [],
    connected: false,
    selectedTrack: null,
    trackPicks: 0,
    selectedClip: null,
    selectedDevice: null,
    selectedClips: [],
    error: null,
    transport: { playing: false, position_beats: 0, at: 0, counting_in: false },
    io: null,
    ioAvailable: null,
    ioError: null,
    pianoKeys: { on: false, octave: 4, velocity: 0.8 },
    lastLoop: null,
    ui: loadUi(),
    dialog: null,

    setProject: (project) => {
      const s = get();
      // Drop selections that no longer exist.
      const clipIds = new Set(project.clips.map((c) => c.id));
      const trackIds = new Set(project.tracks.map((t) => t.id));
      // Unchanged tracks, clips and devices keep their objects: memoized rows skip their render.
      project = share(s.project, nameDevices(project, s.devices));
      const whole = (x: Selected) => (x.selectedClip === null || clipIds.has(x.selectedClip)) && (x.selectedTrack === null || trackIds.has(x.selectedTrack)) && x.selectedClips.every((id) => clipIds.has(id));
      const now: Selected = { selectedClip: s.selectedClip, selectedClips: s.selectedClips, selectedTrack: s.selectedTrack };
      let next = now;
      if (withdrawn && whole(withdrawn)) {
        // What an edit took away is selected again when an undo brings it back.
        next = withdrawn;
        withdrawn = null;
      } else if (!whole(now)) {
        withdrawn ??= now;
        next = {
          selectedClip: now.selectedClip !== null && clipIds.has(now.selectedClip) ? now.selectedClip : null,
          selectedClips: now.selectedClips.filter((id) => clipIds.has(id)),
          selectedTrack: now.selectedTrack !== null && trackIds.has(now.selectedTrack) ? now.selectedTrack : null,
        };
        // An undo that takes the selected clips away (copies, slices) goes back to those selected before them.
        if (steppingBack && !next.selectedClips.length) next = [...trail].reverse().find((x) => x.selectedClips.length > 0 && whole(x)) ?? next;
      }
      steppingBack = false;
      set({ project, lastLoop: project.loop_region ?? s.lastLoop, ...next });
    },
    setDevices: (devices) => set((s) => ({ devices, project: s.project && nameDevices(s.project, devices) })),
    setConnected: (connected) => set({ connected }),
    setError: (error) => set({ error }),
    select: (s) => {
      const before = get();
      withdrawn = null;
      // Nothing at all is selected when another song opens: its clips may have the same ids.
      if (s.selectedTrack === null && s.selectedDevice === null && s.selectedClip === null) trail = [];
      else if (s.selectedClips !== undefined && before.selectedClips.length)
        trail = [...trail.slice(-19), { selectedClip: before.selectedClip, selectedClips: before.selectedClips, selectedTrack: before.selectedTrack }];
      // Another track is picked: a device of the one before is not selected any more, or the rack
      // would bring its track back with the next edit.
      const left = s.selectedTrack !== undefined && s.selectedDevice === undefined && before.project && before.selectedDevice !== null && ownerOf(before.project, before.selectedDevice) !== s.selectedTrack;
      set({ ...s, ...(left ? { selectedDevice: null } : {}), ...(s.selectedTrack !== undefined ? { trackPicks: before.trackPicks + 1 } : {}) });
      // Hardware controller knobs follow the selected device (and a track alone, its first one).
      const { selectedTrack: track, selectedDevice: device, ioAvailable } = get();
      if (ioAvailable && (device !== before.selectedDevice || (s.selectedTrack !== undefined && track !== before.selectedTrack)))
        api.io.focus(track, device).catch(() => {});
    },
    run: (...commands) => execute(commands),
    oneStep: () => {
      const gesture = `step-${Date.now()}-${Math.random()}`;
      return (...commands) => execute(commands, gesture);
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
      steppingBack = true;
      try {
        await api.undo();
      } catch (e) {
        fail(e);
      }
      // The new project comes over the socket about now; with nothing to undo, none does.
      setTimeout(() => (steppingBack = false), 300);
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
      if (back) set({ sought: { beats: 0 } });
      return back ? transportCall("seek", 0) : transportCall("stop");
    },
    togglePlay: () => (get().transport.playing ? get().stop() : get().play()),
    seek: (beats) => {
      const b = Math.max(0, beats);
      clearTimeout(seekTimer);
      seekTimer = setTimeout(() => get().note("seek", { beats: b }), SEEK_LOG_MS);
      set((s) => ({ transport: { ...s.transport, position_beats: b, at: now() }, sought: { beats: b } }));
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
        const help = io.state === "idle" ? recordHelp(get().project, get().selectedTrack, io) : null;
        if (help) {
          const fix = async () => {
            if ("input" in help.fix) return get().setUi({ bottomOpen: true, bottomTab: "input" });
            const track = help.fix.arm;
            await get().run({ type: "set_track_armed", track, armed: true });
            await projectShows(get, (p) => p.tracks.some((t) => t.id === track && t.armed));
            return get().toggleRecord();
          };
          toast(help.text, "error", { label: help.label, run: () => void fix() });
          return;
        }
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

    setIo: (io) => set(io ? { io, ioAvailable: true, ioError: null } : { io: null }),
    loadIo: async () => {
      try {
        set({ io: await api.io.status(), ioAvailable: true, ioError: null });
      } catch (e) {
        // An older studio (404): the UI works without it.
        if (isMissing(e)) return set({ io: null, ioAvailable: false, ioError: null });
        // A read that failed: recording, the keys and MIDI would stay off, so it is asked again.
        if (get().io) return;
        set({ ioError: errorText(e) });
        clearTimeout(ioRetry);
        ioRetry = setTimeout(() => get().connected && !get().io && void get().loadIo(), IO_RETRY_MS);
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
      saveUi(ui);
    },
    toggleBottom: (tab) => {
      const { ui, setUi } = get();
      if (ui.bottomOpen && ui.bottomTab === tab) setUi({ bottomOpen: false });
      else setUi({ bottomOpen: true, bottomTab: tab });
    },
    openClip: (clip) => {
      const c = get().project?.clips.find((x) => x.id === clip);
      withdrawn = null;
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
  const t = transportNow();
  return playheadAt(t, now(), tempoAt(t.position_beats, project?.tempo_bpm ?? 120, project?.tempo_changes), project?.loop_region);
}
