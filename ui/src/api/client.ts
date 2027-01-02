import { noteStatus } from "./auth";
import type {
  LoudnessReadout,
  SandboxChoice,
  Vst3Presets,
  TrackPreset,
  ActionEntry,
  Beats,
  CaptureResult,
  Analysis,
  ChainPreset,
  FavKey,
  PresetList,
  SaveChainBody,
  SavePresetBody,
  SaveTemplateBody,
  Template,
  UserPreset,
  AdjectiveId,
  AdjectiveInfo,
  AdjectiveResult,
  AdjectiveTarget,
  AudioDevices,
  AudioInfo,
  ServerInfo,
  Command,
  DeviceInfoWithPresets,
  MeterFrame,
  PresetInfo,
  Project,
  RunningPlugin,
  AutosaveSettings,
  DemoEntry,
  FileEntry,
  FolderListing,
  UnsavedWork,
  ProjectVersion,
  StartPageData,
  MediaPool,
  ConsolidatePlan,
  UnusedMedia,
  MediaSearch,
  InboxRequest,
  DiskInfo,
  ForgetPreview,
  ForgetRange,
  ForgetResult,
  History,
  LogPrivacy,
  FileStatus,
  Id,
  BounceOptions,
  BounceResult,
  ExportFormat,
  ExportJob,
  ExportMessage,
  ExportPreset,
  ExportRequest,
  MidiImportOptions,
  DawProjectImportOptions,
  DawProjectImportResult,
  ProjectImportOptions,
  ProjectImportResult,
  ScoreExportOptions,
  AudioImportOptions,
  SampleEntry,
  SampleInfo,
  SamplePeaks,
  MidiImportResult,
  ServerMessage,
  ControllersStatus,
  ControllerScriptChoice,
  ControllerProfile,
  VelocityCurve,
  TransportAction,
  TransportState,
  AudioInputRequest,
  MidiMonitorPage,
  IoStatus,
  LiveNote,
  MappingTarget,
  MidiInEvent,
  RecordSettings,
  RecordStopResult, MidiOutputs, InputRoute, PerformanceProfile, ProfileStatus } from "./types";
import { decodePeaks } from "./peaksBinary";
import { wakeFrames } from "../components/ticker";
import { plainError, request } from "../lib/errors";
import { openHere } from "../lib/openedHere";

// Every request here says it in words when it never reaches the studio.
const fetch = request;

/** The studio answered with a failure: `status` tells an older studio without the route (404) from a read that failed. */
export class ReplyError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}
/** The studio has no such route: an older one. */
export const isMissing = (e: unknown) => e instanceof ReplyError && e.status === 404;

/** A reply's JSON body; a failed one throws its `{error}` (or status) as an Error. */
export async function json<T>(res: Response): Promise<T> {
  noteStatus(res.status);
  const text = await res.text();
  let body: unknown = null;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    body = text;
  }
  if (!res.ok) {
    const msg = (body as { error?: string } | null)?.error ?? (typeof body === "string" && body) ?? res.statusText;
    throw new ReplyError(msg ? plainError(msg) : `HTTP ${res.status}`, res.status);
  }
  return body as T;
}

const post = (url: string, body?: unknown) =>
  fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body ?? {}),
  });

const put = (url: string, body: unknown) =>
  fetch(url, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });

/**
 * Logs a taste event (a non-edit that says something about the human's taste: audition,
 * preset browse, solo to listen...). Fire-and-forget: it never blocks the caller and never
 * throws, whether fetch fails or is missing.
 */
export function postEvent(what: string, detail: unknown = null): void {
  try {
    void post("/api/event", { what, detail }).catch(() => {});
  } catch {
    // No fetch (tests, SSR): nothing to log to.
  }
}

export const api = {
  project: () => fetch("/api/project").then((r) => json<Project>(r)),
  /** The live path's performance profile and its knobs. */
  profile: () => fetch("/api/profile").then((r) => json<ProfileStatus>(r)),
  setProfile: (profile: PerformanceProfile) =>
    post("/api/profile", { profile }).then((r) => json<ProfileStatus>(r)),
  /** Runs commands as one undo step; requests in a row with the same `gesture` share theirs. */
  execute: (commands: Command[], gesture?: string) =>
    post("/api/commands", { commands, gesture }).then((r) => json<{ outcomes: { created: number[] }[] }>(r)),
  /** Runs one of the studio's music tools (the MCP's) on the project as the human: one undo step. */
  music: (tool: string, args: Record<string, unknown>) => post(`/api/music/${tool}`, args).then((r) => json<Record<string, unknown>>(r)),
  undo: () => post("/api/undo").then((r) => json<{ undone: boolean }>(r)),
  redo: () => post("/api/redo").then((r) => json<{ redone: boolean }>(r)),
  /** Renders a track to `frozen/<file>.wav` and plays that instead of its devices (one undo step). */
  freezeTrack: (track: Id) => post("/api/tracks/freeze", { track }).then((r) => json<{ track: Id; source: string }>(r)),
  /** Back to running the track's devices; the frozen file stays. */
  unfreezeTrack: (track: Id) => post("/api/tracks/unfreeze", { track }).then((r) => json<{ track: Id }>(r)),
  /** The labelled undo history and where the session stands in it. */
  history: () => fetch("/api/history").then((r) => json<History>(r)),
  /** Undoes or redoes until `position` steps of the history are applied. */
  historyJump: (position: number) => post("/api/history/jump", { position }).then((r) => json<History>(r)),
  adjectives: (device?: Id) =>
    fetch(device === undefined ? "/api/adjectives" : `/api/adjectives?device=${device}`).then((r) => json<AdjectiveInfo[]>(r)),
  /** A device, a track's chain or the master's; `adjective` may be a phrase ("a bit warmer and wider"). */
  adjective: (target: AdjectiveTarget, adjective: AdjectiveId | string, amount = 1, dryRun = false) =>
    post("/api/adjective", { ...target, adjective, amount, dry_run: dryRun }).then((r) => json<AdjectiveResult>(r)),
  /** Moves one adjective to a position (0..1) along its axis. */
  adjectiveTo: (target: AdjectiveTarget, adjective: AdjectiveId | string, to: number) =>
    post("/api/adjective", { ...target, adjective, to }).then((r) => json<AdjectiveResult>(r)),
  devices: () => fetch("/api/devices").then((r) => json<DeviceInfoWithPresets[]>(r)),
  actions: (limit = 200) => fetch(`/api/actions?limit=${limit}`).then((r) => json<ActionEntry[]>(r)),
  /** Play, stop, toggle or seek the realtime transport. */
  transport: (action: TransportAction, beats?: number) =>
    post("/api/transport", beats === undefined ? { action } : { action, beats }).then((r) =>
      json<Partial<TransportState> | null>(r),
    ),
  /** Logs a non-edit that says something about taste (audition, solo, preset browse...). */
  /** Plays (`on`) or releases a note on a track's instrument now: piano keys, note previews. */
  audition: (track: number, pitch: number, on: boolean, velocity = 0.8) =>
    post("/api/audition", { track, pitch, on, velocity }).then((r) => json<{ ok: boolean }>(r)),
  /** Moves a track instrument's pitch wheel (-1..1, held until moved) and/or mod wheel (0..1). */
  wheels: (track: number, wheels: { bend?: number; mod_wheel?: number }) =>
    post("/api/wheels", { track, ...wheels }).then((r) => json<{ ok: boolean }>(r)),
  audio: () => fetch("/api/audio").then((r) => json<AudioInfo>(r)),
  /** Reopens the audio output (a new default device, or the silent clock). */
  disk: () => fetch("/api/status/disk").then((r) => json<DiskInfo>(r)),
  /** The master's integrated loudness, range and true peak start afresh. */
  resetLoudness: () => post("/api/loudness/reset").then((r) => {
    if (!r.ok) throw new Error(`loudness reset: ${r.status}`);
    meters.loudness = null;
    wakeFrames();
  }),
  reopenAudio: (silent?: boolean) => post("/api/audio", { action: "reopen", silent }).then((r) => json<AudioInfo>(r)),
  server: () => fetch("/api/server").then((r) => json<ServerInfo>(r)),
  setLogLevel: (level: "error" | "warn" | "info" | "debug" | "trace") =>
    post("/api/server/log-level", { level }).then((r) => json<{ level: string }>(r)),
  /** The outputs, on the audio API asked for or on `host` (listed without switching to it). */
  audioDevices: (host?: string) =>
    fetch(host ? `/api/audio/devices?host=${encodeURIComponent(host)}` : "/api/audio/devices").then((r) =>
      json<AudioDevices>(r),
    ),
  /** Reopens on `host` ("" = the platform's API) and `device` ("" = the default) at
   * `sample_rate` (0 = the device's) with `buffer_size` frames (0 = the device's); `remember`
   * also writes them to the config file for the next start. */
  setAudioOutput: (out: {
    host?: string;
    device?: string;
    buffer_size?: number;
    sample_rate?: number;
    remember?: boolean;
  }) =>
    post("/api/audio", { action: "reopen", ...out }).then((r) => json<AudioInfo>(r)),
  inbox: {
    list: () => fetch("/api/inbox").then((r) => json<InboxRequest[]>(r)),
    post: (text: string, track?: number) => post("/api/inbox", { text, track }).then((r) => json<InboxRequest>(r)),
    /** Takes back a request no agent has handled. */
    withdraw: (id: number) => post("/api/inbox/withdraw", { id }).then((r) => json<InboxRequest>(r)),
  },
  event: (what: string, detail: unknown = null) => post("/api/event", { what, detail }).then((r) => json<unknown>(r)),
  /** The project's audio files: which are missing, where they went, relinking. */
  media: {
    list: () => fetch("/api/media").then((r) => json<MediaPool>(r)),
    search: (folders?: string[]) => post("/api/media/search", folders?.length ? { folders } : {}).then((r) => json<MediaSearch>(r)),
    /** Points every clip playing `from` at the file `to` (one undo step). */
    relink: (links: { from: string; to: string }[]) => post("/api/media/relink", { links }).then((r) => json<MediaPool>(r)),
    /** Copies outside audio into `<project folder>/Audio` and relinks it (one undo step). */
    consolidate: (dryRun = false) => post("/api/media/consolidate", { dry_run: dryRun }).then((r) => json<ConsolidatePlan>(r)),
    unused: () => fetch("/api/media/unused").then((r) => json<UnusedMedia[]>(r)),
    removeUnused: (paths: string[]) => post("/api/media/unused/remove", { paths }).then((r) => json<{ freed: number }>(r)),
  },
  files: {
    /** A folder's subfolders and projects (default: the studio's projects folder). */
    browse: (dir?: string) =>
      fetch(`/api/files/browse${dir ? `?dir=${encodeURIComponent(dir)}` : ""}`).then((r) => json<FolderListing>(r)),
    makeFolder: (path: string) => post("/api/files/folder", { path }).then((r) => json<FolderListing>(r)),
    current: () => fetch("/api/files/current").then((r) => json<FileStatus>(r)),
    recent: () => fetch("/api/files/recent").then((r) => json<FileEntry[]>(r)),
    /** Takes a project off the recent list (the file stays), or clears the list without a path. */
    forgetRecent: (path?: string) =>
      post("/api/files/recent/forget", path ? { path } : {}).then((r) => json<FileEntry[]>(r)),
    autosaves: () => fetch("/api/files/autosaves").then((r) => json<FileEntry[]>(r)),
    /** The open project's backups (versions its saves replaced), newest first. */
    backups: () => fetch("/api/files/backups").then((r) => json<FileEntry[]>(r)),
    /** The start page: recent projects with what each holds. */
    start: () => fetch("/api/start").then((r) => json<StartPageData>(r)),
    /** The open project's previous versions with what each holds, newest first. */
    versions: () => fetch("/api/files/versions").then((r) => json<ProjectVersion[]>(r)),
    /** Opens a previous version as unsaved changes to the open file. */
    restoreVersion: (path: string) => openHere(post("/api/files/versions/restore", { path }).then((r) => json<FileStatus>(r))),
    new: (name?: string) => openHere(post("/api/files/new", name ? { name } : {}).then((r) => json<FileStatus>(r))),
    /** Absolute, or relative to the studio's projects folder. */
    open: (path: string) => openHere(post("/api/files/open", { path }).then((r) => json<FileStatus>(r))),
    /** Saves to the project's file; fails (409) while it has none: use `saveAs`. */
    save: () => post("/api/files/save").then((r) => json<FileStatus>(r)),
    saveAs: (path: string) => post("/api/files/save-as", { path }).then((r) => json<FileStatus>(r)),
    /** Writes the project to another file and stays on the open one. */
    saveCopy: (path: string) => post("/api/files/save-copy", { path }).then((r) => json<{ path: string }>(r)),
    /** Opens the project's file again, dropping the unsaved changes (autosaved first). */
    revert: () => openHere(post("/api/files/revert").then((r) => json<FileStatus>(r))),
    /** Autosaves newer than their file, and whether the last session crashed. */
    unsaved: () => fetch("/api/files/unsaved").then((r) => json<UnsavedWork>(r)),
    /** Opens an autosave as unsaved changes to the file it came from. */
    recoverUnsaved: (autosave: string) => openHere(post("/api/files/unsaved/open", { autosave }).then((r) => json<FileStatus>(r))),
    /** Deletes one autosave, or all of them without an argument. */
    discardUnsaved: (autosave?: string) =>
      post("/api/files/unsaved/discard", autosave ? { autosave } : {}).then((r) => json<UnsavedWork>(r)),
    /** Forgets the crash; the autosaves stay (File > Unsaved work). */
    dismissCrash: () => post("/api/files/unsaved/dismiss").then((r) => json<UnsavedWork>(r)),
    autosaveSettings: () => fetch("/api/files/autosave-settings").then((r) => json<AutosaveSettings>(r)),
    setAutosaveSettings: (s: Partial<AutosaveSettings>) =>
      post("/api/files/autosave-settings", s).then((r) => json<AutosaveSettings>(r)),
    /** The demo songs built into the studio. */
    demos: () => fetch("/api/files/demos").then((r) => json<DemoEntry[]>(r)),
    /** Opens a demo unsaved, with no file: Save asks where to put it. */
    openDemo: (id: string) => openHere(post("/api/files/demos/open", { id }).then((r) => json<FileStatus>(r))),
  },
  /** Adds a MIDI file's tracks and clips (one undo step). */
  importMidi: (file: Blob, opts: MidiImportOptions = {}) => {
    const q = new URLSearchParams();
    for (const [k, v] of Object.entries(opts)) if (v !== undefined && v !== null) q.set(k, String(v));
    return fetch(`/api/import/midi?${q}`, {
      method: "POST",
      headers: { "content-type": "audio/midi" },
      body: file,
    }).then((r) => json<MidiImportResult>(r));
  },
  /** Adds a DAWproject file's tracks, devices, mixer and clips (one undo step). */
  importDawProject: (file: Blob, opts: DawProjectImportOptions = {}) => {
    const q = new URLSearchParams();
    for (const [k, v] of Object.entries(opts)) if (v !== undefined && v !== null) q.set(k, String(v));
    return fetch(`/api/import/dawproject?${q}`, {
      method: "POST",
      headers: { "content-type": "application/zip" },
      body: file,
    }).then((r) => json<DawProjectImportResult>(r));
  },
  /** Adds another DAW's project or a score (FL Studio .flp, DAWproject, MusicXML): one undo step. */
  importProject: (file: Blob, opts: ProjectImportOptions = {}) => {
    const q = new URLSearchParams();
    for (const [k, v] of Object.entries(opts)) if (v !== undefined && v !== null) q.set(k, String(v));
    return fetch(`/api/import/project?${q}`, {
      method: "POST",
      headers: { "content-type": "application/octet-stream" },
      body: file,
    }).then((r) => json<ProjectImportResult>(r));
  },
  /**
   * Stores a WAV sample; with `track` (an audio track) or `add_track` it is also placed as an
   * audio clip at `start` beats (one undo step).
   */
  importAudio: (file: Blob, opts: AudioImportOptions = {}) => {
    const q = new URLSearchParams();
    for (const [k, v] of Object.entries(opts)) if (v !== undefined && v !== null) q.set(k, String(v));
    return fetch(`/api/import/audio?${q}`, {
      method: "POST",
      headers: { "content-type": "audio/wav" },
      body: file,
    }).then((r) => json<SampleInfo>(r));
  },
  /**
   * An audio clip's sample as min/max peaks, `perSecond` buckets a second (the server may use
   * fewer for a very long sample). `source` is the clip's source as stored in the project.
   */
  samplePeaks: (source: string, perSecond?: number) => {
    const q = new URLSearchParams({ path: source });
    if (perSecond !== undefined) q.set("per_second", String(perSecond));
    // As bytes (decodePeaks): far smaller than the JSON, and no parse.
    q.set("format", "bin");
    return fetch(`/api/samples/peaks?${q}`).then(async (r): Promise<SamplePeaks> => {
      if (!r.ok || !(r.headers.get("content-type") ?? "").includes("octet-stream")) return json<SamplePeaks>(r);
      return decodePeaks(await r.arrayBuffer(), source);
    });
  },
  /** The samples stored in the studio's data folder, by name. */
  samples: () => fetch("/api/samples").then((r) => json<SampleEntry[]>(r)),
  /** Places a stored (or any readable) WAV as an audio clip: on `track`, or a new audio track. */
  placeSample: (path: string, opts: AudioImportOptions = {}) =>
    post("/api/import/audio", { path, ...opts }).then((r) => json<SampleInfo>(r)),
  /** The project (or some tracks) as a MIDI file. */
  exportMidi: async (tracks?: number[]): Promise<Blob> => {
    const r = await post("/api/export/midi", tracks ? { tracks } : {});
    if (!r.ok) await json(r);
    return r.blob();
  },
  /** The project as a DAWproject file (for Bitwig, Studio One, Cubase, ...), audio included. */
  exportDawProject: async (): Promise<Blob> => {
    const r = await post("/api/export/dawproject", {});
    if (!r.ok) await json(r);
    return r.blob();
  },
  /** The MIDI clips as a MusicXML score (MuseScore, Sibelius, Dorico). */
  exportMusicXml: async (opts: ScoreExportOptions = {}): Promise<Blob> => {
    const r = await post("/api/export/musicxml", opts);
    if (!r.ok) await json(r);
    return r.blob();
  },
  /** Bounces the mix and/or stems to WAV files on the studio's disk. */
  exportWav: (opts: BounceOptions) => post("/api/export/wav", opts).then((r) => json<BounceResult>(r)),
  /** Audio export jobs: progress and the result arrive on the socket as `{type:"export"}`. */
  export: {
    formats: () => fetch("/api/export/formats").then((r) => json<{ formats: ExportFormat[] }>(r)).then((b) => b.formats),
    /** The presets an export starts from (mix and stems). */
    presets: () => fetch("/api/export/presets").then((r) => json<{ presets: ExportPreset[] }>(r)).then((b) => b.presets),
    /** Starts a job (202). */
    start: (req: ExportRequest) => post("/api/export", req).then((r) => json<{ job: number }>(r)),
    cancel: (job: number) => post(`/api/export/${job}/cancel`).then((r) => json<{ ok: boolean }>(r)),
    jobs: () => fetch("/api/export/jobs").then((r) => json<{ jobs: ExportJob[] }>(r)).then((b) => b.jobs),
  },
  /** Renders the project offline (from `from_beats`, for `seconds`) and analyses it; null on failure. */
  render: (opts: { from_beats?: number; seconds?: number } = {}) =>
    post("/api/render", opts).then((r) => json<Analysis | null>(r)),
  plugins: {
    /** Looks in the plugin folders again; `new` names what was not there before. */
    rescan: () => post("/api/plugins/rescan", {}).then((r) => json<{ plugins: number; new: string[]; blocked: number }>(r)),
    running: () => fetch("/api/plugins/running").then((r) => json<{ running: RunningPlugin[] }>(r)),
    /** Opens (or closes) a hosted plugin device's own editor window. */
    editor: (device: number, open: boolean) =>
      post("/api/plugins/editor", { device, open }).then((r) => json<{ device: number; editor_open: boolean }>(r)),
    /** Restarts a sandboxed plugin's host process (one that crashed) with its last settings. */
    reload: (device: number) =>
      post(`/api/plugins/${device}/reload`).then((r) => json<{ device: number; reloaded: number; pid: number | null; latency: number | null }>(r)),
    /** The `.vstpreset` files installed for a VST3 device's plugin. */
    vst3Presets: (device: number) => fetch(`/api/plugins/${device}/vst3-presets`).then((r) => json<Vst3Presets>(r)),
    /** Loads one of those presets into the device (its states replace the device's, one undo step). */
    loadVst3Preset: (device: number, path: string) =>
      post(`/api/plugins/${device}/vst3-preset`, { path }).then((r) => json<{ device: number; preset: string }>(r)),
    /** Saves the device's current state as a .vstpreset in the user's preset folder for its plugin. */
    saveVst3Preset: (device: number, name: string, overwrite = false) =>
      post(`/api/plugins/${device}/vst3-preset/save`, { name, overwrite }).then((r) => json<{ device: number; path: string }>(r)),
    /** The plugin kinds chosen to run in a host process of their own. */
    sandbox: () => fetch("/api/plugins/sandboxed").then((r) => json<SandboxChoice>(r)),
    /** Chooses (or un-chooses) a plugin kind for a host process of its own, from its next load on. */
    setSandbox: (kind: string, on: boolean) =>
      put("/api/plugins/sandboxed", { kind, on }).then((r) => json<{ kind: string; on: boolean; kinds: string[] }>(r)),
  },

  /** Device presets the user saved, and every favourite. */
  presets: {
    list: (kind?: string) =>
      fetch(kind ? `/api/presets?${new URLSearchParams({ kind })}` : "/api/presets").then((r) => json<PresetList>(r)),
    /** Saves a device of the project as a preset (409 when the name exists and not `overwrite`). */
    save: (body: SavePresetBody) => post("/api/presets", body).then((r) => json<UserPreset>(r)),
    rename: (kind: string, from: string, to: string) =>
      post("/api/presets/rename", { kind, from, to }).then((r) => json<UserPreset>(r)),
    delete: (kind: string, name: string) => post("/api/presets/delete", { kind, name }).then((r) => json<unknown>(r)),
    /** Applies a user preset to a device of the project (commands: one undo step). */
    apply: (device: Id, name: string, kind?: string) =>
      post("/api/presets/apply", kind ? { device, kind, name } : { device, name }).then((r) => json<unknown>(r)),
    /** Marks (`on`) or unmarks any favourite: device presets (factory too), chains, templates. */
    favourite: (key: FavKey, on: boolean) => post("/api/presets/favourite", { key, on }).then((r) => json<unknown>(r)),
  },
  /** Whole-track chains (instrument and effects) the user saved. */
  chains: {
    list: () => fetch("/api/chains").then((r) => json<ChainPreset[] | { chains: ChainPreset[] }>(r)).then(listOf("chains")),
    save: (body: SaveChainBody) => post("/api/chains", body).then((r) => json<ChainPreset>(r)),
    rename: (from: string, to: string) => post("/api/chains/rename", { from, to }).then((r) => json<ChainPreset>(r)),
    delete: (name: string) => post("/api/chains/delete", { name }).then((r) => json<unknown>(r)),
    /** Replaces the track's instrument and effects with the chain's (one undo step). */
    apply: (track: Id, name: string) => post("/api/chains/apply", { track, name }).then((r) => json<unknown>(r)),
  },
  /** Whole tracks the user saved: chain, mixer, sends and, as a template, clips. */
  trackPresets: {
    list: () => fetch("/api/track-presets").then((r) => json<{ presets: TrackPreset[] }>(r)).then((v) => v.presets),
    save: (body: { track: Id; name: string; keep_clips?: boolean; tags?: string[]; category?: string; overwrite?: boolean }) =>
      post("/api/track-presets", body).then((r) => json<TrackPreset>(r)),
    delete: (name: string) => post("/api/track-presets/delete", { name }).then((r) => json<unknown>(r)),
    /** Adds a new track from a preset at `index` (one undo step); its clips from beat `at`. */
    add: (name: string, index?: number, at = 0) =>
      post("/api/track-presets/add", { name, index, at }).then((r) => json<{ track: Id }>(r)),
  },
  /** Project templates, built in and the user's. */
  templates: {
    list: () =>
      fetch("/api/templates").then((r) => json<Template[] | { templates: Template[] }>(r)).then(listOf("templates")),
    /** Saves the current project as a template. */
    save: (body: SaveTemplateBody) => post("/api/templates", body).then((r) => json<Template>(r)),
    rename: (from: string, to: string) => post("/api/templates/rename", { from, to }).then((r) => json<Template>(r)),
    delete: (name: string) => post("/api/templates/delete", { name }).then((r) => json<unknown>(r)),
    /** Replaces the open project with a new one from the template. */
    new: (name: string) => openHere(post("/api/templates/new", { name }).then((r) => json<FileStatus>(r))),
  },
  /** The human's privacy controls for the action log. */
  log: {
    privacy: () => fetch("/api/log/privacy").then((r) => json<LogPrivacy>(r)),
    /** Pauses (nothing is logged, not even feedback) or resumes logging. */
    setPaused: (paused: boolean) => post("/api/log/privacy", { paused }).then((r) => json<LogPrivacy>(r)),
    /** What `forget` would delete, without deleting it. */
    forgetPreview: (range: ForgetRange) => post("/api/log/forget", range).then((r) => json<ForgetPreview>(r)),
    /** Deletes the range's entries from the log, rotated files included. Cannot be undone. */
    forget: (range: ForgetRange) => post("/api/log/forget", { ...range, confirm: true }).then((r) => json<ForgetResult>(r)),
  },
  /** Live input and recording (studio-io). An older studio has no `/api/io` (404). */
  io: {
    status: () => fetch("/api/io").then((r) => json<IoStatus>(r)),
    /** The MIDI outputs an external instrument can play, and those in use. */
    midiOutputs: () => fetch("/api/io/midi/outputs").then((r) => json<MidiOutputs>(r)),
    /** Sends MIDI clock to an output port, or stops (`null`). */
    /** Follows the clock and transport of a MIDI input (an external master), or stops (`null`). */
    setClockIn: (port: string | null) => post("/api/io/midi/clock-in", { port }).then((r) => json<IoStatus>(r)),
    setClockOut: (port: string | null) => post("/api/io/midi/clock-out", { port }).then((r) => json<IoStatus>(r)),
    setMtcOut: (rate: string | null) => post("/api/io/midi/mtc-out", { rate }).then((r) => json<IoStatus>(r)),
    setTimecodeIn: (follow: boolean) => post("/api/io/midi/timecode-in", { follow }).then((r) => json<IoStatus>(r)),
    connectMidi: (id: string) => post("/api/io/midi/connect", { id }).then((r) => json<IoStatus>(r)),
    /** Sets what an input lets through: channel filter, kinds dropped, remap, transpose, thru. */
    setInputRoute: (id: string, route: Partial<InputRoute>) => post("/api/io/midi/route", { id, route }).then((r) => json<IoStatus>(r)),
    disconnectMidi: (id: string) => post("/api/io/midi/disconnect", { id }).then((r) => json<IoStatus>(r)),
    rescanMidi: () => post("/api/io/midi/rescan").then((r) => json<IoStatus>(r)),
    setAudioInput: (choice: AudioInputRequest) => post("/api/io/audio-input", choice).then((r) => json<IoStatus>(r)),
    setMonitoring: (on: boolean) => post("/api/io/monitoring", { on }).then((r) => json<IoStatus>(r)),
    settings: (patch: Partial<RecordSettings>) => post("/api/io/settings", patch).then((r) => json<IoStatus>(r)),
    /** Records on every armed track (after the count-in, if on); starts the transport. */
    record: () => post("/api/io/record").then((r) => json<IoStatus>(r)),
    /** Stops and lands the recording as one undo step. */
    stop: () => post("/api/io/record/stop").then((r) => json<RecordStopResult>(r)),
    /** A live note (fast path, replies `{}`). */
    note: (note: LiveNote) => post("/api/io/note", note).then((r) => json<unknown>(r)),
    /** Maps the next CC moved on a controller to `target` (an `add_midi_mapping` command). */
    learn: (target: MappingTarget) => post("/api/io/learn", { target }).then((r) => json<IoStatus>(r)),
    cancelLearn: () => post("/api/io/learn/cancel").then((r) => json<IoStatus>(r)),
    /** Controller scripts, the shared focus, and each connected controller with what it controls. */
    controllers: () => fetch("/api/io/controllers").then((r) => json<ControllersStatus>(r)),
    /** Picks a port's script: an id, null for none (plain MIDI), or "auto" to detect it by name. */
    assignController: (port: string, script: ControllerScriptChoice) =>
      post("/api/io/controllers/assign", { port, script }).then((r) => json<ControllersStatus>(r)),
    /** Sets a port's velocity curve; null goes back to its script's. */
    setVelocity: (port: string, curve: VelocityCurve | null) =>
      post("/api/io/controllers/velocity", { port, curve }).then((r) => json<ControllersStatus>(r)),
    /** A controller script in full. */
    script: (id: string) =>
      fetch(`/api/io/controllers/scripts/${encodeURIComponent(id)}`).then((r) => json<ControllerProfile>(r)),
    /** Checks and saves a user script (replacing one with its id); throws the server's reason if invalid. */
    saveScript: (script: ControllerProfile) =>
      post("/api/io/controllers/scripts", { script }).then((r) => json<ControllersStatus>(r)),
    /** Points the controllers' knobs at a device (the UI's selection); a track alone, its first device. */
    focus: (track: Id | null, device: Id | null) =>
      post("/api/io/focus", { track, device }).then((r) => json<ControllersStatus>(r)),
    /** The MIDI monitor: messages from every connected input after sequence number `since`. */
    midiMonitor: (since = 0) => fetch(`/api/io/midi/monitor?since=${since}`).then((r) => json<MidiMonitorPage>(r)),
    /** Step input on (`clip`) or off (`clip: null`); absent fields keep their value. */
    step: (body: { clip: Id | null; cursor?: Beats; step?: Beats; gate?: number }) => post("/api/io/step", body).then((r) => json<IoStatus>(r)),
    /** Capture MIDI: the last phrase played while not recording becomes a clip (one undo step). */
    capture: (body: { track?: Id; start?: Beats } = {}) => post("/api/io/capture", body).then((r) => json<CaptureResult>(r)),
    /** Moves the step cursor: 1 = a rest, -1 = back a step. */
    stepAdvance: (steps: number) => post("/api/io/step/advance", { steps }).then((r) => json<IoStatus>(r)),
  },
};

/** A list reply, whether it came bare or wrapped as `{ <field>: [...] }`. */
function listOf<F extends string>(field: F) {
  return <T>(body: T[] | { [k in F]: T[] } | null): T[] =>
    Array.isArray(body) ? body : ((body as { [k in F]: T[] } | null)?.[field] ?? []);
}

/** A preset's params as a plain map, whichever shape the server sent. */
export function presetParams(p: PresetInfo): Record<string, number> {
  return Array.isArray(p.params) ? Object.fromEntries(p.params) : { ...p.params };
}

/**
 * The latest meter frame from the socket. Meters update ~30 times a second, so they bypass React
 * state: meter widgets read this from `requestAnimationFrame`. `at` is `performance.now()` of the
 * frame; treat a frame older than ~300 ms as silence.
 */
export const meters: {
  latest: MeterFrame | null;
  at: number;
  /** The last loudness heard. What counts "since the reset" still holds once the sound stops. */
  loudness: LoudnessReadout | null;
} = { latest: null, at: 0, loudness: null };

/** A `{type:"meters"}` socket message as a frame: every field the studio sends, defaults filled. */
export function meterFrameOf(msg: Partial<MeterFrame>): MeterFrame {
  return {
    tracks: msg.tracks ?? {},
    track_rms: msg.track_rms,
    master: msg.master ?? [0, 0],
    master_rms: msg.master_rms,
    master_analysis: msg.master_analysis,
    loudness: msg.loudness,
    reduction: msg.reduction,
    cpu: msg.cpu,
  };
}

/** How many recent controller messages `midiIn.recent` keeps. */
export const MIDI_IN_RECENT = 64;

/**
 * The last controller message (WS `midi_in`), for activity lights read from animation frames,
 * and the most recent ones (newest last, with `performance.now()` arrival) for the test view.
 */
export const midiIn: { latest: MidiInEvent | null; at: number; recent: (MidiInEvent & { at: number })[] } = {
  latest: null,
  at: 0,
  recent: [],
};

/** The last controller status pushed on the socket (WS `controllers`); `at` is `performance.now()`. */
export const controllersPush: { latest: ControllersStatus | null; at: number } = { latest: null, at: 0 };
const midiListeners = new Set<(e: MidiInEvent) => void>();
/** Hears every controller message (WS `midi_in`) until the returned function is called. */
export function onMidiIn(listener: (e: MidiInEvent) => void): () => void {
  midiListeners.add(listener);
  return () => midiListeners.delete(listener);
}

export interface StudioHandlers {
  project: (p: Project) => void;
  transport?: (t: TransportState) => void;
  meters?: (m: MeterFrame) => void;
  io?: (s: IoStatus) => void;
  midiIn?: (e: MidiInEvent) => void;
  controllers?: (s: ControllersStatus) => void;
  export?: (m: ExportMessage) => void;
  connection?: (connected: boolean) => void;
  /** The studio knows other plugins than before. */
  devices?: () => void;
  /** The studio said it is stopping; reconnecting continues until it is back. */
  shutdown?: () => void;
}

/** Hands one socket message to its handler (and the meter / MIDI activity buffers). */
export function dispatchMessage(msg: ServerMessage, handlers: StudioHandlers) {
  switch (msg.type) {
    case "project":
      handlers.project(msg.project);
      break;
    case "transport": {
      const t: TransportState = { playing: msg.playing, position_beats: msg.position_beats };
      if (typeof msg.counting_in === "boolean") t.counting_in = msg.counting_in;
      handlers.transport?.(t);
      break;
    }
    case "meters": {
      const frame = meterFrameOf(msg);
      meters.latest = frame;
      meters.at = performance.now();
      if (frame.loudness) meters.loudness = frame.loudness;
      handlers.meters?.(frame);
      break;
    }
    case "io": {
      const { type, ...status } = msg;
      handlers.io?.(status);
      break;
    }
    case "midi_in": {
      const e: MidiInEvent = { kind: msg.kind, channel: msg.channel, number: msg.number, value: msg.value };
      if (typeof msg.port === "string") e.port = msg.port;
      midiIn.latest = e;
      midiIn.at = performance.now();
      midiIn.recent.push({ ...e, at: midiIn.at });
      if (midiIn.recent.length > MIDI_IN_RECENT) midiIn.recent.splice(0, midiIn.recent.length - MIDI_IN_RECENT);
      handlers.midiIn?.(e);
      for (const l of midiListeners) l(e);
      break;
    }
    case "controllers": {
      const { type, ...status } = msg;
      controllersPush.latest = status;
      controllersPush.at = performance.now();
      handlers.controllers?.(status);
      break;
    }
    case "export":
      handlers.export?.(msg);
      break;
    case "devices":
      handlers.devices?.();
      break;
    case "shutdown":
      handlers.shutdown?.();
      break;
  }
}

/**
 * Calls `apply` at most once per animation frame, with the newest value: a project is the whole
 * song, so a later one makes the earlier ones unneeded. Immediate while the page is hidden (no
 * frames run there).
 */
export function latestPerFrame<T>(apply: (v: T) => void): (v: T) => void {
  let pending: { value: T } | null = null;
  return (value) => {
    if (typeof requestAnimationFrame !== "function" || document.hidden) {
      pending = null;
      apply(value);
      return;
    }
    if (pending) {
      pending.value = value;
      return;
    }
    const slot = { value };
    pending = slot;
    requestAnimationFrame(() => {
      // Superseded by an immediate apply (the page got hidden): that one was the newest.
      if (pending !== slot) return;
      pending = null;
      apply(slot.value);
    });
  };
}

/** What this page shows, told to the studio over /ws (it analyses only what is on screen). */
const liveView = { spectrum: false };
let liveSocket: WebSocket | null = null;

function sendLiveView(): void {
  if (liveSocket?.readyState === WebSocket.OPEN) {
    liveSocket.send(JSON.stringify({ type: "view", ...liveView }));
  }
}

/** Says whether a spectrum view is on screen. Sent again after every reconnect. */
export function setSpectrumViewed(shown: boolean): void {
  liveView.spectrum = shown;
  sendLiveView();
}

/** Live updates from the studio over /ws, reconnecting on loss. Returns an unsubscribe. */
export function subscribe(input: StudioHandlers): () => void {
  const handlers: StudioHandlers = { ...input, project: latestPerFrame(input.project) };
  let ws: WebSocket | null = null;
  let closed = false;
  let retry: ReturnType<typeof setTimeout> | undefined;
  const connect = () => {
    const proto = location.protocol === "https:" ? "wss" : "ws";
    ws = new WebSocket(`${proto}://${location.host}/ws`);
    liveSocket = ws;
    ws.onopen = () => {
      sendLiveView();
      handlers.connection?.(true);
    };
    ws.onmessage = (e) => {
      let msg: ServerMessage;
      try {
        msg = JSON.parse(e.data);
      } catch {
        return;
      }
      wakeFrames();
      dispatchMessage(msg, handlers);
    };
    ws.onclose = () => {
      handlers.connection?.(false);
      if (!closed) retry = setTimeout(connect, 1000);
    };
  };
  connect();
  return () => {
    closed = true;
    clearTimeout(retry);
    liveSocket = null;
    ws?.close();
  };
}
