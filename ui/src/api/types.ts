// Mirrors crates/studio-core (model.rs, command.rs) and studio-device. Keep in step with them.

export type Id = number;
export type Beats = number;

export interface Project {
  name: string;
  tempo_bpm: number;
  time_signature: [number, number];
  tracks: Track[];
  clips: Clip[];
  master: Bus;
  loop_region: [Beats, Beats] | null;
  /** Arrangement markers, sorted by beat; each starts a section that runs to the next. */
  markers: Marker[];
  /** Tempo changes after the start, sorted by beat; `tempo_bpm` is the tempo at the start. Absent when there are none. */
  tempo_changes?: TempoChange[];
  /** Time signature changes after the start, sorted by beat; `time_signature` is the meter at the start. Absent when there are none. */
  meter_changes?: MeterChange[];
  /** Automation lanes (at most one per target). Left out of the JSON when there are none. */
  automation?: AutomationLane[];
  /** The master's automation mode (its volume lane and the master chain's devices). Absent: `read`. */
  master_automation_mode?: AutomationMode;
  next_id: Id;
  /** Controller mappings made by MIDI learn (studio-core live.rs). */
  midi_mappings: MidiMapping[];
  metronome: Metronome;
  /** The mixer's pan law; absent means "compensated". */
  pan_law?: PanLaw;
  /** Credits and notes; left out while empty. */
  info?: ProjectInfo;
  /** VCA faders; absent when there are none. */
  vcas?: Vca[];
  /** Mixer scenes to recall; absent when there are none. */
  scenes?: MixerScene[];
  /** Soundbanks of the library this project links (`SoundbankLink`); absent when there are none. */
  soundbanks?: SoundbankLink[];
  revision?: number;
  can_undo?: boolean;
  can_redo?: boolean;
  /** What undo and redo would do: the step's label ("Set track volume"), null when nothing. */
  undo_label?: string | null;
  redo_label?: string | null;
  /** The file the project is saved in (server-side), and whether it has unsaved changes. */
  file?: ProjectFileStatus;
}

export interface ProjectFileStatus {
  path: string | null;
  dirty: boolean;
  /** Unix ms when this song was opened: another number, another opening. Older studios leave it out. */
  opened_at_ms?: number;
}

/** `GET /api/files/current` (and the reply of new, open, recover, save, save-as). */
export interface FilesCurrent {
  path: string | null;
  name: string;
  dirty: boolean;
  revision: number;
  /** Only on `GET current`. */
  projects_dir?: string;
  /** Only on `GET current`: an autosave newer than the saved file, for `POST /api/files/recover`. */
  recovery?: FileEntry | null;
}

/** A demo song built into the studio (`GET /api/files/demos`, `routes/demos.rs`). */
export interface DemoEntry {
  /** Its folder under `demos/`; open it with `POST /api/files/demos/open {id}`. */
  id: string;
  name: string;
  style: string;
}

/** A recent project or an autosave, from `/api/files/recent` and `/api/files/autosaves`. */
export interface FileEntry {
  path: string;
  name: string;
  /** Unix time in seconds. */
  at: number;
}

/** An autosave holding work its project file does not have (`/api/files/unsaved`). */
export interface UnsavedItem {
  /** The autosave file: pass it to `unsaved/open` or `unsaved/discard`. */
  autosave: string;
  /** The project file it belongs to; null for a project never saved. */
  source: string | null;
  name: string;
  /** Unix seconds when it was autosaved. */
  at: number;
  /** Unix seconds when the project file was last written, if it exists. */
  saved_at: number | null;
  tracks: number;
  clips: number;
}

/** `GET /api/files/unsaved`. */
export interface UnsavedWork {
  /** The last session that did not stop cleanly (until dismissed), else null. */
  crashed: { pid: number; started: number } | null;
  items: UnsavedItem[];
}

/** `GET/POST /api/files/autosave-settings`. */
export interface AutosaveSettings {
  enabled: boolean;
  /** At most this long between autosaves while there are unsaved changes. */
  interval_secs: number;
  /** Autosave this long after the last edit (0: only on the interval). */
  idle_secs: number;
  /** How many previous versions each save keeps next to the project (0: none). */
  backups_keep: number;
}

/** A project at a glance (`studio_files::summary`): for lists of files. */
export interface ProjectSummary {
  name: string;
  tempo_bpm: number;
  time_signature: [number, number];
  tracks: number;
  clips: number;
  length_beats: number;
  duration_secs: number;
  /** One row per track (the first 16): its colour and its clips as [start, end] fractions. */
  thumbnail: ThumbRow[];
}

export interface ThumbRow {
  color: string;
  clips: [number, number][];
}

/** A recent project on the start page (`GET /api/start`). */
export interface StartRecent {
  path: string;
  name: string;
  /** Unix seconds: last opened or saved. */
  at: number;
  /** Null when the file cannot be read. */
  summary: ProjectSummary | null;
}

/** `GET /api/start`. */
export interface StartPageData {
  recent: StartRecent[];
}

/** A previous version of the open project (`GET /api/files/versions`). */
export interface ProjectVersion {
  /** The backup file. */
  path: string;
  /** Unix seconds when it was replaced by a save. */
  at: number;
  /** Null when the backup cannot be read. */
  summary: ProjectSummary | null;
}

/** `GET /api/files/browse`: a folder for the Open and Save dialogs. */
export interface FolderListing {
  dir: string;
  /** Null at a root. */
  parent: string | null;
  /** Folders first, then `.nervess` projects. */
  entries: { name: string; path: string; kind: "folder" | "project"; bytes: number | null; modified: number | null }[];
  /** Starting points: projects folder, home, music, recent projects' folders. */
  places: { name: string; path: string }[];
}

/** An audio file the project plays (`GET /api/media`). */
export interface MediaFile {
  /** As the clips have it: relative to the project's folder, or absolute. */
  source: string;
  /** Where that resolves to. */
  path: string;
  exists: boolean;
  bytes: number | null;
  /** Clips (and frozen tracks) playing it. */
  uses: number;
  tracks: string[];
}

/** `GET /api/media` (and the reply of `relink`). */
export interface MediaPool {
  /** The folder relative sources resolve in. */
  base: string;
  files: MediaFile[];
  missing: number;
}

/** `POST /api/media/consolidate`: what collecting the audio into `<project folder>/Audio` copies. */
export interface ConsolidatePlan {
  copies: { source: string; from: string; to: string; new_source: string; bytes: number }[];
  in_pool: string[];
  missing: string[];
  bytes: number;
  /** False for a dry run. */
  applied: boolean;
}

/** A file in the project's `Audio/` that nothing (not even a kept version) plays. */
export interface UnusedMedia {
  path: string;
  bytes: number;
}

/** `POST /api/media/search`. */
export interface MediaSearch {
  folders: string[];
  /** Per missing source, the files found by name, best first. */
  found: { source: string; candidates: string[] }[];
}

/** From `beat` on, the tempo is `bpm` (until the next change). */
export interface TempoChange {
  beat: Beats;
  bpm: number;
}

/** From `beat` on, the meter is `numerator`/`denominator` (until the next change). */
export interface MeterChange {
  beat: Beats;
  numerator: number;
  denominator: number;
}

/** A named point in the arrangement ("Intro", "Drop"): a locator and the start of a section. */
export interface Marker {
  id: Id;
  beat: Beats;
  name: string;
  /** Hex colour; empty means the theme's marker colour. */
  color: string;
}

/** A value that changes over the arrangement: breakpoints for one target. */
export interface AutomationLane {
  id: Id;
  target: AutomationTarget;
  /** Sorted by beat; the value holds before the first point and after the last. */
  points: AutomationPoint[];
  /** A disabled lane keeps its points; the target plays its own (manual) value. */
  enabled: boolean;
}

/** Volumes and send levels in dB (-144..24), pan -1..1, device params in their ParamInfo
 * min..max. `send_level`: the send from `track` to the return track `target` (it must exist). */
export type AutomationTarget =
  | { type: "track_volume"; track: Id }
  | { type: "track_pan"; track: Id }
  | { type: "master_volume" }
  | { type: "device_param"; device: Id; param: string }
  | { type: "send_level"; track: Id; target: Id };

export interface AutomationPoint {
  beat: Beats;
  /** In the target's own units. */
  value: number;
  /** Tension of the segment to the next point, -1..1 (0 default): for `linear`, >0 slow then fast, <0 the reverse. */
  curve?: number;
  /** How the segment to the next point moves (model.rs `CurveShape`). Absent: `linear`. */
  shape?: CurveShape;
}

/** linear: a line bent by `curve`; exponential: fast then settling; s_curve: eases out and in;
 * step: holds, then jumps at the next point; bezier: a cubic ease whose `curve` is its tension. */
export type CurveShape = "linear" | "exponential" | "s_curve" | "step" | "bezier";

/** A channel's automation mode (model.rs `AutomationMode`). off: lanes do not play (manual
 * values); read/touch/latch/write: lanes play (they differ only in how a pass is recorded);
 * trim: the volume lane is a dB offset added to the fader (0 = no change). */
export type AutomationMode = "off" | "read" | "touch" | "latch" | "write" | "trim";

/** `return`: an effect bus other tracks send to. `group`: a folder track; the tracks in it mix
 * through its bus. Neither holds clips. */
export type TrackKind = "instrument" | "audio" | "return" | "group";

export interface Track {
  id: Id;
  name: string;
  kind: TrackKind;
  color: string;
  instrument: Device | null;
  bus: Bus;
  mute: boolean;
  solo: boolean;
  armed: boolean;
  /** The group track this one sits in (absent: none). */
  group?: Id | null;
  /** Set while the track is frozen: the pre-rendered audio it plays instead of its devices. */
  frozen?: string;
  /** Sends to return or group tracks; absent when there are none. Return tracks do not send. */
  sends?: Send[];
  /** Solo safe: other tracks' solos never silence it. Absent when not. */
  solo_safe?: boolean;
  /** Fader link group, 0-25 (A-Z): faders, mutes and solos of a group move together. */
  link?: number | null;
  /** The VCA fader it is assigned to. */
  vca?: Id | null;
  /** The icon it shows, by name; absent: the UI picks one from its kind and instrument. */
  icon?: string | null;
  /** How the track's lanes (volume, pan, sends, its devices) play and record. Absent: `read`. */
  automation_mode?: AutomationMode;
}

/** A send from a track to a return track or a group (bus) track. */
export interface Send {
  /** The return or group track it feeds. */
  target: Id;
  level_db: number;
  /** Taps after the effects, before the fader and pan; otherwise after them. */
  pre_fader: boolean;
}

export interface Bus {
  volume_db: number;
  pan: number;
  effects: Device[];
  /** Input gain before the effects, dB (-24..+24). Absent at 0. */
  trim_db?: number;
  /** Input polarity flipped, before the effects. Absent when not. */
  phase_invert?: boolean;
  /** Stereo width after the effects: 0 mono, 1 as is, 2 twice as wide. Absent at 1. */
  width?: number;
  /** Summed to mono after the width (on the master: the whole mix). Absent when not. */
  mono?: boolean;
  /** Track delay in ms, -100..100: later when positive, earlier when negative (absent: 0). */
  delay_ms?: number;
}

/** A VCA fader: adds its level to (and its mute mutes) the tracks assigned to it, without moving their faders. */
export interface Vca {
  id: Id;
  name: string;
  color: string;
  volume_db: number;
  mute: boolean;
}

/** A mixer scene: every strip's settings at one moment (studio-core `MixerScene`). */
export interface MixerScene {
  id: Id;
  name: string;
  master_db: number;
  strips: SceneStrip[];
  vcas?: { vca: Id; volume_db: number; mute: boolean }[];
}

export interface SceneStrip {
  track: Id;
  volume_db: number;
  pan: number;
  mute: boolean;
  solo: boolean;
  trim_db: number;
  phase_invert: boolean;
  width: number;
  sends?: Send[];
}

/** A VCA fader: adds its level to (and its mute mutes) the tracks assigned to it, without moving their faders. */
export interface Vca {
  id: Id;
  name: string;
  color: string;
  volume_db: number;
  mute: boolean;
}

/** A mixer scene: every strip's settings at one moment (studio-core `MixerScene`). */
export interface MixerScene {
  id: Id;
  name: string;
  master_db: number;
  strips: SceneStrip[];
  vcas?: { vca: Id; volume_db: number; mute: boolean }[];
}

export interface SceneStrip {
  track: Id;
  volume_db: number;
  pan: number;
  mute: boolean;
  solo: boolean;
  trim_db: number;
  phase_invert: boolean;
  width: number;
  sends?: Send[];
}

/** A VCA fader: adds its level to (and its mute mutes) the tracks assigned to it, without moving their faders. */
export interface Vca {
  id: Id;
  name: string;
  color: string;
  volume_db: number;
  mute: boolean;
}

/** A mixer scene: every strip's settings at one moment (studio-core `MixerScene`). */
export interface MixerScene {
  id: Id;
  name: string;
  master_db: number;
  strips: SceneStrip[];
  vcas?: { vca: Id; volume_db: number; mute: boolean }[];
}

export interface SceneStrip {
  track: Id;
  volume_db: number;
  pan: number;
  mute: boolean;
  solo: boolean;
  trim_db: number;
  phase_invert: boolean;
  width: number;
  sends?: Send[];
}

/** How pan knobs share a channel between left and right (studio-core `PanLaw`). */
export type PanLaw = "compensated" | "minus3" | "minus4_5" | "minus6" | "balance";

export interface Device {
  id: Id;
  kind: string;
  name: string;
  params: Record<string, number>;
  /** String values that are not numbers, e.g. a sampler's "sample" path. */
  data: Record<string, string>;
  bypass: boolean;
  /** For an effect: the track whose signal keys it (after its effects, before its fader). */
  sidechain?: Id;
}

export interface Clip {
  id: Id;
  track: Id;
  name: string;
  start: Beats;
  length: Beats;
  content: ClipContent;
  /** Passes of a loop recording; `content` is the working copy of `active_take`. */
  takes?: Take[];
  active_take?: Id;
  /** Link group: clips with the same link share their content (an edit to one edits all). */
  link?: Id;
  /** A MIDI clip's controller curves (pitch bend, aftertouch, CCs), one lane per controller. */
  controllers?: ControllerLane[];
  /** Clip envelopes: automation that plays while the clip does, at most one per target. */
  envelopes?: ClipEnvelope[];
}

/** What a controller lane drives (studio_core::Controller). */
export type Controller = { type: "pitch_bend" } | { type: "aftertouch" } | { type: "cc"; number: number };

/** One breakpoint: beats from the clip's start; value -1..1 for pitch bend, else 0..1. */
export interface ControlPoint {
  beat: Beats;
  value: number;
}

/** Straight lines between points, holding the first and last value outside them. */
export interface ControllerLane {
  controller: Controller;
  points: ControlPoint[];
}

/** Automation a clip carries (model.rs `ClipEnvelope`): it moves, copies and cuts with the clip. */
export interface ClipEnvelope {
  /** The clip's own track's volume or pan, or a param of one of that track's devices. */
  target: AutomationTarget;
  /** Sorted by beat, relative to the clip's start; held before the first and after the last. */
  points: AutomationPoint[];
  mode: ClipEnvelopeMode;
}

/** absolute: replaces the lane (or manual) value while the clip plays; modulate: adds to it
 * (in the target's units), kept in the target's range. */
export type ClipEnvelopeMode = "absolute" | "modulate";

export interface Take {
  id: Id;
  name: string;
  content: ClipContent;
  /** For a comp take: which take plays where (beats from the clip's start). */
  comp?: CompSegment[];
}

/** One part of a comp (`studio_core::CompSegment`). */
export interface CompSegment {
  take: Id;
  start: Beats;
  end: Beats;
}

/** Overdub adds, replace clears the span first, takes keeps each pass as a take of the clip. */
export type RecordMode = "overdub" | "replace" | "takes";

/** A controller CC mapped to a target (MIDI learn); `min`/`max` are 0..1 of the target's range. */
export interface MidiMapping {
  id: Id;
  /** 0..15, or null for any channel. */
  channel: number | null;
  cc: number;
  target: MappingTarget;
  min: number;
  max: number;
}

export type MappingTarget =
  | { type: "param"; device: Id; param: string }
  | { type: "bypass"; device: Id }
  | { type: "track_volume"; track: Id }
  | { type: "track_pan"; track: Id }
  | { type: "track_mute"; track: Id }
  | { type: "track_solo"; track: Id }
  | { type: "track_armed"; track: Id }
  | { type: "master_volume" }
  | { type: "tempo" };

export type ClickSound = "click" | "beep" | "wood";

export interface Metronome {
  enabled: boolean;
  /** -60..+6 dB. */
  volume_db: number;
  accent: boolean;
  sound: ClickSound;
  /** The master, or its own output pair (channels `first`, `first + 1`, 0-based). */
  output: { type: "master" } | { type: "cue"; first: number };
  /** 0..8. */
  count_in_bars: number;
  only_while_recording: boolean;
}

export type ClipContent =
  | { type: "midi"; notes: Note[] }
  | {
      type: "audio";
      source: string;
      offset_seconds: number;
      gain_db: number;
      fade_in_beats: number;
      fade_out_beats: number;
      /** Left out when every property is at its default. */
      props?: AudioClipProps;
      /** Tempo-following, warp markers and pitch; absent for a plain clip. */
      warp?: Warp;
    };

/** Mirrors `studio_core::NormalizeMode`. */
export type NormalizeMode = "peak" | "rms" | "lufs";

/** Mirrors `studio_core::FadeCurve`. */
export type FadeCurve = "linear" | "equal_power" | "exponential" | "logarithmic" | "s_curve";

/** One point of a clip's gain envelope, in content seconds (offset_seconds + time into the clip). */
export interface GainPoint {
  seconds: number;
  db: number;
}

/** Mirrors `studio_core::AudioClipProps`: non-destructive clip processing. */
export interface AudioClipProps {
  fade_in_curve: FadeCurve;
  fade_out_curve: FadeCurve;
  reversed: boolean;
  /** A reversed clip plays file second `reverse_anchor - q` for content second `q`. */
  reverse_anchor: number;
  normalize: boolean;
  normalize_peak_db: number;
  /** Absent in projects from before the loudness modes: peak. */
  normalize_mode?: NormalizeMode;
  /** The RMS (dBFS) or LUFS target of the rms and lufs modes. */
  normalize_loudness_db?: number;
  remove_dc: boolean;
  gain_envelope?: GainPoint[];
}

/** How a warped clip is stretched (`studio_core::WarpMode`). */
export type WarpMode = "tonal" | "beats" | "repitch";

/** Pins a moment of the sample to a beat of the clip (`studio_core::WarpMarker`). */
export interface WarpMarker {
  id: Id;
  /** Seconds into the sample file. */
  sample_seconds: number;
  /** Beats from the clip's start in the arrangement. */
  beat: Beats;
}

/** An audio clip's stretch and pitch settings (`studio_core::Warp`). */
export interface Warp {
  /** Follow the project's tempo. */
  enabled: boolean;
  original_bpm?: number;
  mode: WarpMode;
  /** Sorted by sample time; beats rise with it. */
  markers?: WarpMarker[];
  /** Semitones, -48..48. */
  transpose: number;
  /** -100..100. */
  cents: number;
  preserve_formants: boolean;
}

export interface Note {
  id: Id;
  pitch: number;
  start: Beats;
  length: Beats;
  velocity: number;
  /** Muted notes stay in the clip but do not play (absent when false). */
  muted?: boolean;
}

export interface NoteSpec {
  pitch: number;
  start: Beats;
  length: Beats;
  velocity?: number;
}

/** A command as the studio takes it: `type` plus its fields (see command.rs). */
export type Command = { type: string; [field: string]: unknown };

/** What the human says about the song (`studio_core::ProjectInfo`); not used for sound. */
export interface ProjectInfo {
  artist: string;
  genre: string;
  /** As written, e.g. "F minor". */
  key: string;
  /** Free text: ideas, lyrics, to-dos. */
  notes: string;
  tags: string[];
}

/** Each field given replaces that field; fields left out stay. */
export type SetProjectInfoCommand = {
  type: "set_project_info";
  artist?: string;
  genre?: string;
  key?: string;
  notes?: string;
  tags?: string[];
};

/** Adds a send to a return track, or updates the one there. */
export type SetSendCommand = { type: "set_send"; track: Id; target: Id; level_db: number; pre_fader: boolean };
export type RemoveSendCommand = { type: "remove_send"; track: Id; target: Id };
/** The automation commands (command.rs), typed. Each is a `Command`. */
export type AutomationCommand =
  | { type: "add_automation_lane"; target: AutomationTarget; points?: AutomationPoint[] }
  | { type: "remove_automation_lane"; lane: Id }
  /** Replaces every point (the studio sorts them by beat). */
  | { type: "set_automation_points"; lane: Id; points: AutomationPoint[] }
  /** A point already at that beat stays, before the new one (a step). */
  | { type: "add_automation_point"; lane: Id; point: AutomationPoint }
  /** Removes the points with from <= beat <= to. */
  | { type: "remove_automation_points"; lane: Id; from: Beats; to: Beats }
  | { type: "set_automation_enabled"; lane: Id; enabled: boolean }
  /** One recorded pass over from <= beat <= to: replaces the lane's points there by `points`
   * (all within from..to), making the lane if the target has none and holding the old value
   * at both edges so it stays continuous. `thin`: thin the written points with that tolerance. */
  | { type: "write_automation"; target: AutomationTarget; from: Beats; to: Beats; points: AutomationPoint[]; thin?: number | null }
  /** Simplifies the points in from..to (absent: unbounded). `tolerance` is a fraction of the
   * target's range (volumes -60..24 dB, pan -1..1, device params the lane's own value span). */
  | { type: "thin_automation"; lane: Id; from?: Beats | null; to?: Beats | null; tolerance: number }
  /** A track's mode, or the master's with `track` null or absent. */
  | { type: "set_automation_mode"; track?: Id | null; mode: AutomationMode }
  /** Links a soundbank of the library to the project (replacing the link with the same id). */
  | { type: "link_soundbank"; link: SoundbankLink }
  /** Removes a soundbank link; devices still pointing at it stay silent until re-pointed. */
  | { type: "unlink_soundbank"; id: string };

/** Points every audio clip playing `from` at `to` instead (one undo step). */
export type RelinkAudioCommand = { type: "relink_audio"; from: string; to: string };

/** The clip envelope commands (command.rs), typed. Each is a `Command`. */
export type ClipEnvelopeCommand =
  /** Adds or replaces the clip's envelope for `target`; no points removes it. `mode` defaults to absolute. */
  | { type: "set_clip_envelope"; clip: Id; target: AutomationTarget; points: AutomationPoint[]; mode?: ClipEnvelopeMode }
  | { type: "remove_clip_envelope"; clip: Id; target: AutomationTarget };

export type Unit =
  | "normal" | "hz" | "db" | "ms" | "seconds" | "semitones" | "cents"
  | "ratio" | "bpm" | "choice" | "toggle" | "generic";

export interface ParamInfo {
  id: string;
  name: string;
  min: number;
  max: number;
  default: number;
  unit: Unit;
  choices: string[];
  group: string;
}

export interface DeviceInfo {
  kind: string;
  name: string;
  role: "instrument" | "effect";
  category: string;
  description: string;
  params: ParamInfo[];
  /** Effects: whether it listens to a sidechain (key) input (GET /api/devices). */
  sidechain?: boolean;
}

export interface ActionEntry {
  seq: number;
  at_ms: number;
  actor: { kind: "human" | "agent"; name: string };
  source: "ui" | "mcp" | "api" | "script";
  action: "command" | "rejected" | "undo" | "redo" | "event";
  command?: Command;
  /** What a `command` action created (ids) and the name of what it removed, as studio-core's `Outcome`. */
  outcome?: { created: Id[]; removed?: string };
  /**
   * Whether a `command` joined the undo step of the command before it (a batch's later commands,
   * a gesture's further steps). Missing in logs written before the session recorded it.
   */
  joins?: boolean;
  error?: string;
  what?: string;
  /** A taste `event`'s free-form detail. */
  detail?: unknown;
  project: string;
  tempo_bpm: number;
}

/** One undo step as studio-core's `history::Step`: a command, a batch or a gesture. */
export interface HistoryStep {
  /** "Set track volume", "Add track + 3 more", or the name a tool gave it. */
  label: string;
  actor: { kind: "human" | "agent"; name: string };
  source: "ui" | "mcp" | "api" | "script";
  at_ms: number;
  /** The step's commands (the first 32 of a longer one; `count` says how many). */
  commands: Command[];
  count: number;
  /** Whether `label` was given by whoever made the step rather than made from its commands. */
  named: boolean;
}

/** `GET /api/history` (studio-core's `History`): `position` of `steps` are applied. */
export interface History {
  position: number;
  /** Undoable steps oldest first, then redoable ones, next first. */
  steps: HistoryStep[];
  /** Whether older steps fell off the session's 500-step limit. */
  truncated: boolean;
  revision: number;
  /** `POST /api/history/jump`: how many steps it undid or redid. */
  moved?: number;
}

/** A request the human posted to agents (studio-log `inbox::Request`), with its reply once handled. */
export interface InboxRequest {
  id: number;
  text: string;
  track?: Id;
  /** The song it was written in, when that is not the one open: `track` is one of that song's. */
  song?: string;
  /** Who posted it: "human" or an agent's name. */
  by: string;
  at_ms: number;
  handled?: { reply: string; by: string; at_ms: number };
}

/** `GET`/`POST /api/log/privacy`: whether the action log is paused (nothing is logged while it is). */
export interface LogPrivacy {
  paused: boolean;
}

/** `POST /api/log/forget` body. Unix ms, inclusive; `until_ms` defaults to now. */
export interface ForgetRange {
  since_ms: number;
  until_ms?: number;
}

/** `POST /api/log/forget` without `confirm`: what would be deleted. */
export interface ForgetPreview {
  preview: true;
  entries: number;
  /** Entries per `ActionEntry.action` ("command", "event", "undo"...). */
  by_action: Partial<Record<ActionEntry["action"], number>> & Record<string, number>;
  first_seq: number | null;
  last_seq: number | null;
}

/** `POST /api/log/forget` with `confirm: true`: what was deleted (rotated files included). */
export interface ForgetResult {
  forgotten: { entries: number; first_seq: number | null; last_seq: number | null };
}

/** A preset as a device ships it (studio-device `Preset`); params arrive as [id, value] pairs. */
export interface PresetInfo {
  name: string;
  tags: string[];
  params: [string, number][] | Record<string, number>;
}

/** Where a hosted plugin comes from (`PluginDesc` in studio-host). */
export interface PluginSource {
  format: "clap" | "vst3" | "lv2";
  vendor: string;
  version: string;
}

/** `DeviceInfo` with the presets the server may list alongside it, and for hosted plugins
 * (kinds `clap:`, `vst3:`, `lv2:`) their format and vendor. */
export interface DeviceInfoWithPresets extends DeviceInfo {
  presets?: PresetInfo[];
  plugin?: PluginSource;
}

/** Transport state as the studio reports it (WS `transport`, POST /api/transport). */
export interface TransportState {
  playing: boolean;
  position_beats: Beats;
  /** The metronome is counting in before a recording (the playhead waits). */
  counting_in?: boolean;
}

/** `panic` silences every note and effect tail at once. */
export type TransportAction = "play" | "stop" | "seek" | "toggle" | "panic";

/** How the audio thread is scheduled (`studio_engine::rt::RealtimeStatus`). */
export interface RealtimeStatus {
  realtime: boolean;
  /** fifo, rr, other, batch, idle or unknown. */
  policy: string;
  priority: number;
  /** already (the sound server's), direct, rtkit, off (NERVESS_NO_REALTIME), none, unknown. */
  via: string;
  error?: string;
  /** Each render worker's own result, when the engine has realtime workers. */
  workers?: RealtimeStatus[];
}

/** What the studio plays on (GET /api/audio); `device` is null on the silent clock. */
export interface AudioInfo {
  /** The audio API it plays through (`alsa`, `jack`, ...); null on the silent clock. */
  host?: string | null;
  device: string | null;
  sample_rate: number;
  channels: number;
  /** Why there is no device, when there is none. */
  fallback: string | null;
  /** How the audio thread is scheduled; null on the silent clock. */
  realtime?: RealtimeStatus | null;
  /** Render time over the time the audio covers (1.0 = the deadline). */
  cpu_load: number;
  xruns: number;
  /** The buffer size asked for in frames; null is the device's default. */
  buffer_size: number | null;
  /** How far what is heard trails the transport: the delay compensation the devices' latency needs, in frames. */
  latency_frames?: number;
  /** Render to speakers in ms, as the device reports it (null until it has). */
  output_latency_ms?: number | null;
  /** Playing, but the device stopped calling back (it is being reopened). */
  stalled: boolean;
  /** Frames per callback the output last asked for (its buffer size); 0 before it ran. */
  block_frames: number;
}

/** `GET /api/status/disk`: room on the drive that holds the projects folder. */
export interface DiskInfo {
  path: string;
  /** Null where the platform does not say. */
  free_bytes: number | null;
  total_bytes: number | null;
}

/** The output devices there are and what is asked for (GET /api/audio/devices); null is the
 * default. */
export interface AudioDevices {
  devices: string[];
  device: string | null;
  buffer_size: number | null;
  /** The audio APIs this build has (`alsa`, `jack`, ...). */
  hosts: AudioHost[];
  /** The API and sample rate asked for (null: the defaults). */
  host: string | null;
  sample_rate: number | null;
  /** Each device with the usual rates and the buffer range it offers. */
  details: AudioDeviceDetail[];
}

export interface AudioHost {
  id: string;
  /** Usable now (JACK: a JACK server or PipeWire's JACK is running). */
  available: boolean;
  default: boolean;
}

export interface AudioDeviceDetail {
  name: string;
  default: boolean;
  sample_rates: number[];
  default_sample_rate: number | null;
  /** [min, max] frames, when the device has a range. */
  buffer_range: [number, number] | null;
}

/** The studio process (GET /api/server): how it was started, never the token. */
export interface ServerInfo {
  version: string;
  /** `ip:port` it listens on. */
  addr: string;
  /** Whether requests need the auth token. */
  auth: boolean;
  allowed_origins: string[];
  max_body_mb: number;
  config_file: string | null;
  data_dir: string;
  log_dir: string;
  log_level: string;
  plugin_paths: string[];
  /** Seconds between autosaves; 0 is off. */
  autosave_secs: number;
  /** Unix seconds. */
  started_at: number;
  uptime_secs: number;
  pid: number;
  os: string;
  arch: string;
}

/** Peak levels per channel, linear (1.0 = 0 dBFS). */
export type StereoLevel = [number, number];

/** Centre frequencies (Hz) of `MasterAnalysis.bands`: ISO third octaves, as `BAND_HZ` in
 * studio-engine's `master_analysis.rs`. */
export const SPECTRUM_BANDS_HZ: readonly number[] = [
  20, 25, 31.5, 40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800, 1000, 1250, 1600, 2000, 2500,
  3150, 4000, 5000, 6300, 8000, 10000, 12500, 16000, 20000,
];

/** The master's stereo picture and spectrum (studio-engine `MasterAnalysis`). */
export interface MasterAnalysis {
  /** Correlation of left and right over ~300 ms: +1 mono, 0 unrelated, -1 out of phase; 0 when silent. */
  correlation: number;
  /** -1 all left, 0 centred, +1 all right. */
  balance: number;
  /** Side energy over total: 0 mono, 0.5 wide, 1 out of phase. */
  width: number;
  /** Linear level per band of `SPECTRUM_BANDS_HZ` (a full-scale sine at the centre reads 1.0). */
  bands: number[];
}

/** Loudness of the master (BS.1770), measured live by the engine (studio-engine `live_loudness`); absent while nothing has played. */
export interface LoudnessReadout {
  /** LUFS over 400 ms; null below the gate / when silent. */
  momentary: number | null;
  /** LUFS over 3 s. */
  short_term: number | null;
  /** Gated LUFS since the meter was reset. */
  integrated: number | null;
  /** Oversampled peak, dBTP. */
  true_peak: number | null;
  /** Loudness range since the reset, LU. */
  range?: number | null;
}

export interface MeterFrame {
  /** Keyed by track id (as a string, JSON object keys). */
  tracks: Record<string, StereoLevel>;
  /** RMS per channel, linear, by track id; absent from older studios (and when no track plays). */
  track_rms?: Record<string, StereoLevel>;
  master: StereoLevel;
  /** Master RMS per channel, linear. */
  master_rms?: StereoLevel;
  master_analysis?: MasterAnalysis;
  loudness?: LoudnessReadout | null;
  /** Gain reduction (dB, > 0) by device id, while effects turn their signal down. */
  reduction?: Record<string, number>;
  /** What the devices and tracks cost the audio thread. */
  cpu?: CpuFrame;
  /** Each track's share of the audio deadline (1.0 = all of it) by track id; tracks costing
   * under 0.01% are left out. */
  dsp?: Record<string, number>;
}

/**
 * Render time as a share of the block's real-time budget (0.031 = 3.1% of the deadline),
 * smoothed over about half a second. Entries below 0.05% are left out.
 */
export interface CpuFrame {
  /** By device id: an instrument (with its note handling) or one effect. */
  devices: Record<string, number>;
  /** By track id: everything the track rendered (instrument, clips, effects). */
  tracks: Record<string, number>;
  /** The master chain's effects. */
  master: number;
}

/** The open project's file (GET /api/files/current and every files call). */
export interface FileStatus {
  path: string | null;
  name: string;
  dirty: boolean;
  revision: number;
  /** Unix seconds of the last autosave of the unsaved changes, or null. */
  autosaved_at?: number | null;
  projects_dir?: string;
}

/** POST /api/import/midi query (studio-files `ImportOptions`). */
export interface MidiImportOptions {
  at?: Beats;
  instrument?: string;
  drum_instrument?: string;
  set_tempo?: boolean;
}

export interface MidiImportResult {
  tracks: number;
  notes: number;
  /** Controller messages (CC, pitch bend, channel aftertouch) brought in as clip lanes. */
  controller_events?: number;
  /** The tempo taken from the file; null when the song kept its own. */
  tempo_bpm?: number | null;
  /** The tempo the file was written at, taken or not. */
  file_tempo_bpm?: number | null;
  length_beats?: number;
}

/** POST /api/import/dawproject query (studio-server `routes/dawproject.rs`). */
export interface DawProjectImportOptions {
  /** Where the clips start, in beats. */
  at?: Beats;
  /** Take the name, tempo map, markers and master too (default: when the project is empty). */
  whole_project?: boolean;
  /** The file's name, for the folder its audio is unpacked to. */
  name?: string;
}

/** What a DAWproject import brought in (studio-files `dawproject::Import`). */
export interface DawProjectImportResult {
  application?: string | null;
  name?: string | null;
  tracks: number;
  clips: number;
  notes: number;
  tempo_bpm?: number | null;
  length_beats?: number;
  /** Plugins the file uses (`clap:<id>`, `vst3:<id>`). */
  plugins: string[];
  /** What could not be brought over, one line each. */
  warnings: string[];
  audio_dir?: string | null;
}

/** POST /api/import/project query (studio-server `routes/interchange.rs`). */
export interface ProjectImportOptions {
  /** `dawproject`, `flp`, `als`, `rpp` or `musicxml`; default from `name`'s extension. */
  format?: string;
  at?: Beats;
  whole_project?: boolean;
  /** The file's name. */
  name?: string;
}

/** What a project import brought in (studio-files `interchange::Summary`). */
export interface ProjectImportResult extends DawProjectImportResult {
  format: "daw_project" | "flp" | "musicxml" | "als" | "rpp";
}

/** POST /api/export/musicxml body. */
export interface ScoreExportOptions {
  tracks?: Id[];
  /** Grid steps per quarter note: 4 = sixteenths. */
  grid?: number;
  /** The compressed `.mxl` (a zip holding the score) rather than plain `.musicxml`. */
  compressed?: boolean;
}

/** POST /api/import/audio query. */
export interface AudioImportOptions {
  name?: string;
  /** An audio track to place the clip on… */
  track?: Id;
  /** …or a new audio track for it. */
  add_track?: boolean;
  start?: Beats;
}

/** A stored sample (studio-files `SampleInfo`). */
export interface SampleInfo {
  path: string;
  seconds: number;
  sample_rate: number;
  channels: number;
  bits_per_sample: number;
  /** When it was also placed: what each command made (the new track, if one was asked for, then the clip). */
  outcomes?: { created: Id[] }[];
}

/**
 * GET /api/samples/peaks: a sample's waveform overview (studio-files `Peaks` + the resolved
 * path). `min[i]` / `max[i]` are the lowest / highest value of any channel in bucket `i` of
 * `frames_per_bucket` frames, in -1..1.
 */
export interface SamplePeaks {
  path: string;
  seconds: number;
  sample_rate: number;
  channels: number;
  frames: number;
  frames_per_bucket: number;
  /** Rust `Vec<f32>`: an array from the JSON reply, a Float32Array from the binary one. */
  min: ArrayLike<number>;
  max: ArrayLike<number>;
}

/** A stored sample as GET /api/samples lists it (studio-files `SampleEntry`). */
export interface SampleEntry extends SampleInfo {
  /** The name it was imported under. */
  name: string;
}

/** POST /api/export/wav body (studio-files `BounceOptions` + path). */
export interface BounceOptions {
  path?: string;
  sample_rate?: number;
  bit_depth?: "16" | "24" | "32f";
  from_beats?: Beats;
  to_beats?: Beats | null;
  tail_seconds?: number;
  mix?: boolean;
  stems?: boolean;
  tracks?: Id[] | null;
  master_fx?: boolean;
  normalize_db?: number | null;
}

/** studio-engine `Analysis` of a bounced file. */
export interface Analysis {
  seconds: number;
  peak_db: number;
  rms_db: number;
  clipped_samples: number;
  rms_envelope_db: number[];
  stereo_correlation: number;
  /** Integrated loudness (BS.1770, gated); null when silent. */
  loudness_lufs: number | null;
}

export interface BounceResult {
  files: { path: string; track: Id | null; name: string; analysis: Analysis }[];
}

// ---- Live input and recording (studio-io) ----
// Mirrors studio_io::IoStatus (crates/studio-io): `GET /api/io` and the WS `io` message.

/** Kinds of message an input route can drop. */
export type MidiMessageKind = "notes" | "cc" | "pitch_bend" | "pressure" | "program" | "system";

/** An input's filter, remap, transpose and MIDI thru (studio_io::input_route::InputRoute). */
export interface InputRoute {
  /** Channels (1-16) let in; empty lets every channel in. */
  channels: number[];
  block: MidiMessageKind[];
  /** Moves every channel message to this channel (1-16); null keeps it. */
  channel: number | null;
  /** Semitones added to notes, -48..48. */
  transpose: number;
  /** Output port the input is echoed to; null for no thru. */
  thru: string | null;
}

export interface MidiPort {
  id: string;
  name: string;
  connected: boolean;
  /** What it lets through (studio_io::input_route::InputRoute); the default passes everything. */
  route?: InputRoute;
}

export interface AudioInputDevice {
  id: string;
  name: string;
  channels: number;
  sample_rate: number;
}

export interface AudioInputChoice {
  device: string;
  /** 0-based. */
  first_channel: number;
  stereo: boolean;
}

export interface QuantizeSettings {
  /** Grid in beats (0.25 = 1/16). */
  grid: number;
  /** 0..1. */
  strength: number;
  /** Quantise note ends too. */
  ends: boolean;
}

export type RecordState = "idle" | "count_in" | "recording";

export interface RecordSettings {
  mode: RecordMode;
  /** Quantise-on-record; null = off. */
  quantize: QuantizeSettings | null;
  /** Punch in/out region in beats; null = off. */
  punch: [Beats, Beats] | null;
  /** Count in (the project's `metronome.count_in_bars`) before recording. */
  count_in: boolean;
  /** When the audio input is heard (`studio_io::MonitorMode`). */
  monitor: MonitorMode;
  /** Latency compensation: recorded audio lands this many ms earlier (0..1000). */
  audio_offset_ms: number;
  /** The same for live MIDI notes. */
  midi_offset_ms: number;
  /** Bars of the song played before the record point when recording from a stop (0 = off). */
  pre_roll_bars: number;
  /** Cycle merge: MIDI loop passes add up into one instead of becoming takes. */
  loop_merge: boolean;
}

/** `GET /api/io/midi/outputs`: the MIDI output ports, and the ones an external instrument plays. */
export interface MidiOutputs {
  ports: { id: string; name: string }[];
  open: string[];
}

/** Off; Auto = while an audio track is armed, except during plain playback; On = always. */
export type MonitorMode = "off" | "auto" | "on";

export interface IoStatus {
  /** Built with real MIDI/audio input support. */
  hardware: boolean;
  midi_inputs: MidiPort[];
  audio_inputs: AudioInputDevice[];
  /** The selected recording input. */
  audio_input: AudioInputChoice | null;
  /** Hear the audio input through the armed track. */
  monitoring: boolean;
  /** Linear peak of the selected input over the last ~50 ms. */
  input_peak: StereoLevel;
  settings: RecordSettings;
  state: RecordState;
  /** Beat the recording started at. */
  record_start: Beats | null;
  /** MIDI learn waiting for a CC for this target. */
  learn: MappingTarget | null;
  /** The MIDI output the studio sends its clock to (the studio as clock master). */
  clock_out?: string | null;
  clock_out_mtc?: string | null;
  /** Step input while on (`studio_io::StepInput`). */
  step_input?: StepInput | null;
  /** Notes played while not recording that a capture would land (`POST /api/io/capture`). */
  capture_notes?: number;
  /** The MIDI input the studio follows as clock master, and what it hears from it. */
  clock_in?: { port: string; running: boolean; timecode?: boolean; bpm: number | null; beat: number } | null;
  /** The latency audio recordings compensate, as the devices report it (`null`: not reported). */
  latency?: RecordLatency;
}

/** What a recording moves earlier: the devices' latency, in ms (`studio_io::RecordLatency`). */
export interface RecordLatency {
  input_ms: number | null;
  output_ms: number | null;
  /** Input plus output (the manual offset is separate). */
  compensation_ms: number;
}

/** `POST /api/io/capture` answer: the new status, the clips made and how many notes landed. */
export interface CaptureResult {
  status: IoStatus;
  created: Id[];
  notes: number;
}

/** `POST /api/io/audio-input` body. */
export interface AudioInputRequest {
  device: string | null;
  first_channel?: number;
  stereo?: boolean;
}

/** `POST /api/io/note` body: a live note (the computer keyboard as piano). */
export interface LiveNote {
  pitch: number;
  /** 0..1. */
  velocity: number;
  on: boolean;
  /** Without it the note goes to the armed instrument tracks. */
  track?: Id;
}

/** `POST /api/io/record/stop` reply. */
export interface RecordStopResult {
  status: IoStatus;
  /** Clips the recording created. */
  created: Id[];
}

/** Activity from a hardware controller (WS `midi_in`, throttled). */
export interface MidiInEvent {
  /** The MIDI input it came from (`MidiPort.id`); older studios leave it out. */
  port?: string;
  kind: "note_on" | "note_off" | "cc";
  channel: number;
  number: number;
  value: number;
}

// Hardware controller scripts (studio-io `controllers`): `GET /api/io/controllers`.

/** How a controller speaks (studio_io::controllers::Protocol). */
export type Protocol = "midi" | "mackie" | "hui";

/** A transport or navigation button a script maps (studio_io::controllers::Button). */
export type ControllerButton =
  | "play" | "stop" | "record" | "loop" | "rewind" | "forward" | "metronome" | "undo" | "redo"
  | "track_prev" | "track_next" | "device_prev" | "device_next" | "page_prev" | "page_next"
  | "bank_prev" | "bank_next" | "marker_set" | "marker_prev" | "marker_next";

/** A controller script in brief (studio_io::controllers::ProfileSummary). */
export interface ProfileSummary {
  id: string;
  name: string;
  vendor: string;
  protocol: Protocol;
  knobs: number;
  faders: number;
  pads: number;
  buttons: ControllerButton[];
  notes: string;
}

/** What every connected controller works now (studio_io::controllers::Focus). */
export interface ControllerFocus {
  track: Id | null;
  device: Id | null;
  /** The page of the focused device's params the knobs are on (0-based). */
  page: number;
  /** The index of the first track the faders work. */
  bank: number;
}

/** One knob and what it controls (studio_io::controllers::KnobView). */
export interface KnobView {
  index: number;
  label: string;
  /** Where the value sits, 0..1. */
  position: number;
  /** Turning the hardware knob moves the value now; false while soft takeover waits for it. */
  following: boolean;
}

/** Soft takeover for knobs and faders (studio_io::controllers::Takeover). */
export type Takeover = "jump" | "pickup" | "scale";

/** What a controller controls now (studio_io::controllers::SurfaceView). */
export interface SurfaceView {
  /** The script's id. */
  profile: string;
  /** The focused device's name; null when the knobs work track pans. */
  device: string | null;
  /** 0-based. */
  page: number;
  pages: number;
  takeover: Takeover;
  knobs: KnobView[];
  /** Track names under the faders. */
  faders: string[];
}

/** A connected controller (studio_io::ControllerStatus). */
export interface ControllerStatus {
  port: string;
  /** The script it uses; null for plain MIDI. */
  script: string | null;
  /** Chosen by hand rather than detected by the port's name. */
  assigned: boolean;
  /** How its keys and pads respond: the port's own curve, else its script's. */
  velocity: VelocityCurve;
  view: SurfaceView | null;
}

/** `GET /api/io/controllers` (studio_io::ControllersStatus plus the scripts known). */
export interface ControllersStatus {
  scripts: ProfileSummary[];
  focus: ControllerFocus;
  controllers: ControllerStatus[];
}

/** `POST /api/io/controllers/assign`: a script id, null for none (plain MIDI), or "auto". */
export type ControllerScriptChoice = string | null;

/** How hard a key must be hit for how loud a note (studio_io::controllers::VelocityCurve). */
export type VelocityCurve = "linear" | "soft" | "hard" | { fixed: number };

/** How an encoder sends its value (studio_io::controllers::EncoderMode). */
export type EncoderMode = "absolute" | "relative_offset" | "relative_twos" | "relative_signed";

/** A row of knobs, faders or strip buttons: one CC each (studio_io::controllers::ControlBank). */
export interface ControlBank {
  cc: number[];
  /** 1-16; any channel when left out. */
  channel?: number;
  /** "absolute" when left out. */
  mode?: EncoderMode;
}

/** Drum pads: one note each (studio_io::controllers::PadBank). */
export interface PadBank {
  notes: number[];
  channel: number;
}

/** What a button sends (studio_io::controllers::Trigger). */
export interface ControllerTrigger {
  cc?: number;
  note?: number;
  channel?: number;
}

/**
 * A full controller script (studio_io::controllers::ControllerProfile):
 * `GET /api/io/controllers/scripts/{id}`, saved with `POST /api/io/controllers/scripts`.
 */
export interface ControllerProfile {
  id: string;
  name: string;
  vendor?: string;
  notes?: string;
  /** Words a port's name must contain for the script to be picked. */
  match?: string[];
  exclude?: string[];
  protocol?: Protocol;
  knobs?: ControlBank;
  faders?: ControlBank;
  pads?: PadBank;
  solo?: ControlBank;
  mute?: ControlBank;
  arm?: ControlBank;
  select?: ControlBank;
  buttons?: Partial<Record<ControllerButton, ControllerTrigger>>;
  leds?: boolean;
  motorized?: boolean;
  /** The first strip this unit works (a Mackie extender beside the main unit: 8). */
  strip_offset?: number;
  velocity?: VelocityCurve;
}


/**
 * One incoming MIDI message decoded for display (studio-io `monitor::Decoded`). Channels are
 * 1..16. A note-on with velocity 0 stays a `note_on` here (live input plays it as a note-off).
 */
export type MidiDecoded =
  | { kind: "note_on"; channel: number; note: number; velocity: number }
  | { kind: "note_off"; channel: number; note: number; velocity: number }
  | { kind: "poly_pressure"; channel: number; note: number; value: number }
  | { kind: "control_change"; channel: number; cc: number; value: number }
  | { kind: "program_change"; channel: number; program: number }
  | { kind: "channel_pressure"; channel: number; value: number }
  /** -8192..8191. */
  | { kind: "pitch_bend"; channel: number; value: number }
  | { kind: "sysex" }
  | { kind: "time_code"; value: number }
  /** MIDI beats (sixteenths) from the start. */
  | { kind: "song_position"; value: number }
  | { kind: "song_select"; value: number }
  | { kind: "tune_request" | "clock" | "start" | "continue" | "stop" | "active_sensing" | "reset" | "unknown" };

export type MidiKind = MidiDecoded["kind"];

/** A message kept by the MIDI monitor (studio-io `MonitoredMessage`). */
export type MonitoredMidi = {
  /** Sequence number, from 1, across every input. */
  seq: number;
  /** Milliseconds since the studio started. */
  at_ms: number;
  /** The input port's id. */
  port: string;
  /** The message's bytes (at most 16; `length` is the full length, for SysEx). */
  bytes: number[];
  length: number;
} & MidiDecoded;

/** `GET /api/io/midi/monitor?since=` reply: messages after `since`, oldest first. */
export interface MidiMonitorPage {
  messages: MonitoredMidi[];
  /** The `since` to ask with next time (the last sequence number so far). */
  next: number;
  /** Messages after `since` the studio no longer keeps (it keeps the last 256). */
  dropped: number;
}

// Audio export (studio-export, `routes/export.rs`): formats, the request, the job and its report.

export type ExportFormatId = "wav" | "flac" | "mp3" | "ogg" | "opus";
export type ExportBitDepth = "16" | "24" | "32f";

/** One format the studio can write (`GET /api/export/formats`). Lossy ones have bitrates, no bit depths. */
export interface ExportFormat {
  id: ExportFormatId;
  name: string;
  ext: string;
  bit_depths: ExportBitDepth[];
  lossy: boolean;
  bitrates_kbps: number[];
}

export type ExportRange = { kind: "song" } | { kind: "loop" } | { kind: "selection"; from_beats: Beats; to_beats: Beats };

export type ExportNormalize =
  | { mode: "none" }
  | { mode: "peak"; db: number }
  | { mode: "lufs"; lufs: number; true_peak_db: number; limit: boolean };

/** Tags written into the files; `cover` is a PNG/JPEG path on the studio's machine. */
export interface ExportMetadata {
  title?: string;
  artist?: string;
  album?: string;
  album_artist?: string;
  date?: string;
  genre?: string;
  comment?: string;
  composer?: string;
  copyright?: string;
  isrc?: string;
  track_number?: number;
  cover?: string;
}

export interface ExportStems {
  /** Track ids; absent: every top-level unmuted track and the returns. */
  tracks?: Id[];
  master_fx: boolean;
  /** Also write the mix next to the stems. */
  mix: boolean;
  same_gain_as_mix: boolean;
}

/** `POST /api/export` body. `path` is a file or folder for a mix, a folder for stems; absent: the server's default. */
/** An export preset (`GET /api/export/presets`): a full set of options to start from. */
export interface ExportPreset {
  id: string;
  name: string;
  description: string;
  kind: "mix" | "stems";
  options: {
    range: ExportRange;
    format: ExportFormatId;
    bit_depth: ExportBitDepth;
    bitrate_kbps?: number | null;
    sample_rate: number;
    render_rate?: number | null;
    dither: "none" | "tpdf" | "shaped";
    normalize: ExportNormalize;
    tail_seconds: number;
    wrap_tail: boolean;
    channels: "mono" | "stereo";
  };
  stems?: ExportStems;
}

export interface ExportRequest {
  kind: "mix" | "stems" | "sections";
  path?: string;
  range: ExportRange;
  format: string;
  bit_depth: ExportBitDepth;
  bitrate_kbps?: number;
  sample_rate: number;
  render_rate?: number | null;
  dither: "none" | "tpdf" | "shaped";
  normalize: ExportNormalize;
  tail_seconds: number;
  channels: "mono" | "stereo";
  metadata: ExportMetadata;
  wrap_tail?: boolean;
  stems?: ExportStems;
}

export interface ExportProgress {
  stage: string;
  file: string;
  index: number;
  count: number;
  /** 0..1 of the whole job. */
  fraction: number;
}

/** How one delivery platform would play a file back. */
export interface PlatformLoudness {
  name: string;
  target_lufs: number;
  max_true_peak_db: number;
  gain_db: number;
  true_peak_over: boolean;
  verdict: string;
}

export interface LoudnessReport {
  integrated_lufs: number | null;
  short_term_max_lufs: number | null;
  momentary_max_lufs: number | null;
  lra: number | null;
  true_peak_db: number;
  sample_peak_db: number;
  plr_db: number | null;
  /** One value a second; null where it is silent. */
  short_term_lufs: (number | null)[];
  platforms: PlatformLoudness[];
}

/** A file an export wrote. `track` is null for the mix. */
export interface Exported {
  path: string;
  track: Id | null;
  name: string;
  format: string;
  bit_depth: string;
  sample_rate: number;
  /** A lossy file's bitrate. */
  bitrate_kbps?: number | null;
  channels: number | string;
  seconds: number;
  bytes: number;
  gain_db: number;
  limited_db: number;
  short_of_target: boolean;
  loudness: LoudnessReport;
}

export type ExportJobState = "running" | "done" | "failed" | "cancelled";

/** `GET /api/export/jobs` entry. */
export interface ExportJob {
  job: number;
  state: ExportJobState;
  progress?: ExportProgress;
  files?: Exported[];
  error?: string;
}

/** `{type:"export"}` socket message. */
export type ExportMessage =
  | { type: "export"; job: number; state: "running"; progress: ExportProgress }
  | { type: "export"; job: number; state: "done"; files: Exported[] }
  | { type: "export"; job: number; state: "failed"; error: string }
  | { type: "export"; job: number; state: "cancelled" };

/** Messages the studio sends over /ws. */
export type ServerMessage =
  | { type: "project"; project: Project }
  | ({ type: "transport" } & TransportState)
  | ({ type: "meters" } & MeterFrame)
  | ({ type: "io" } & IoStatus)
  | ({ type: "midi_in" } & MidiInEvent)
  | ({ type: "controllers" } & ControllersStatus)
  | ExportMessage
  /** The known plugins changed (a rescan): read `/api/devices` again. */
  | { type: "devices" }
  /** The studio is stopping (it autosaved first); the socket closes next. */
  | { type: "shutdown" };

// User presets, chains and templates (studio-files `presets.rs`) and their HTTP replies.

/** A device preset the user saved (studio-files `UserPreset`). */
export interface UserPreset {
  name: string;
  /** The device kind it is for, e.g. "synth.fm4". */
  kind: string;
  tags: string[];
  /** The user's own category ("Bass", "Pad", ...); empty when unsorted. */
  category: string;
  params: Record<string, number>;
  data: Record<string, string>;
  /** Seconds since the Unix epoch. */
  created: number;
  modified: number;
}

/** A user preset as GET /api/presets lists it. */
export interface ListedUserPreset extends UserPreset {
  favourite: boolean;
}

/** GET /api/presets?kind= */
export interface PresetList {
  presets: ListedUserPreset[];
  /** Every favourite key, factory presets, chains and templates included. */
  favourites: FavKey[];
}

/** One device of a chain preset, without its project id. */
export interface DeviceSnapshot {
  kind: string;
  name: string;
  params: Record<string, number>;
  data: Record<string, string>;
  bypass: boolean;
}

/** A track's instrument and effect chain the user saved (mixer settings left out). */
export interface ChainPreset {
  name: string;
  tags: string[];
  category: string;
  instrument: DeviceSnapshot | null;
  effects: DeviceSnapshot[];
  created: number;
  modified: number;
}

/** A send of a saved track, to a return found again by name (`studio_files::track_presets`). */
export interface SendSnapshot {
  target: string;
  level_db: number;
  pre_fader: boolean;
}

/** A whole track saved to add again: its chain, mixer, sends and (as a template) its clips. */
export interface TrackPreset {
  name: string;
  tags: string[];
  category: string;
  kind: TrackKind;
  track_name: string;
  color: string;
  volume_db: number;
  pan: number;
  chain: ChainPreset;
  sends?: SendSnapshot[];
  /** Clips from the preset's beat 0; absent when it kept none. */
  clips?: Clip[];
  created: number;
  modified: number;
}

/** A project to start a new one from. */
export interface Template {
  name: string;
  /** "House", "Hip Hop", ...; empty for the user's own unsorted templates. */
  genre: string;
  description: string;
  tags: string[];
  /** Built in: cannot be renamed or deleted. */
  builtin: boolean;
  /** The project itself (a listing may leave it out). */
  project?: Project;
  created: number;
  modified: number;
}

/**
 * What a favourite points at, in its stored string form: `device:<kind>:<name>` (factory or
 * user preset), `chain:<name>` or `template:<name>`.
 */
export type FavKey = `device:${string}:${string}` | `chain:${string}` | `template:${string}`;

/** POST /api/presets: saves a device of the project as a user preset. */
export interface SavePresetBody {
  device: Id;
  name: string;
  tags: string[];
  category: string;
  overwrite: boolean;
}

/** POST /api/chains: saves a track's chain. */
export interface SaveChainBody {
  track: Id;
  name: string;
  tags: string[];
  category: string;
  overwrite: boolean;
}

/** POST /api/templates: saves the project as a template. */
export interface SaveTemplateBody {
  name: string;
  genre: string;
  description: string;
  tags: string[];
  /** Keep the clips; otherwise only tracks, devices and mix are kept. */
  keep_clips: boolean;
  overwrite: boolean;
}

/** An adjective of `studio-semantic` (`GET /api/adjectives`). */
export type AdjectiveId =
  | "brighter" | "darker" | "warmer" | "punchier" | "wider" | "more_space" | "dirtier" | "softer";

export interface AdjectiveInfo {
  id: AdjectiveId;
  label: string;
  description: string;
  /** With `?device=`: whether it would move anything on that device now. */
  available?: boolean;
  /** With `?device=`: how many more steps would still change something (counted up to 8). */
  steps_left?: number;
  /** With `?device=`: where the device sits along the word's axis, 0 (as little) to 1 (as much). */
  position?: number;
}

/** One parameter an adjective moved (`studio_semantic::Change`). */
export interface ParamChange {
  param: string;
  name: string;
  unit: Unit;
  from: number;
  to: number;
}

/** What `POST /api/adjective` acts on. */
export type AdjectiveTarget = { device: Id } | { track: Id; children?: boolean } | { master: true };

export interface AdjectiveResult {
  adjective: AdjectiveId;
  /** Every device's changes. */
  changes: ParamChange[];
  devices: { device: Id; changes: ParamChange[]; at_limit: AdjectiveId[] }[];
  /** On a track: the sends to reverb and delay returns that "more space" moved. */
  sends?: { to: string; from_db: number; to_db: number }[];
}

/** A `.vstpreset` file installed for a VST3 plugin (`GET /api/plugins/{device}/vst3-presets`). */
export interface Vst3Preset {
  /** The file name without `.vstpreset`. */
  name: string;
  path: string;
  /** Sub-folders between the plugin's folder and the file, e.g. "Bass". */
  folder: string;
}

/** The VST3 presets for a device's plugin, and the folder the user's own presets go in. */
export interface Vst3Presets {
  plugin: string;
  presets: Vst3Preset[];
  user_folder: string | null;
}

/** Which plugin kinds run in a host process of their own (`GET /api/plugins/sandboxed`). */
export interface SandboxChoice {
  kinds: string[];
  /** `NERVESS_STUDIO_PLUGIN_SANDBOX` runs every plugin in a host process; the choice is moot. */
  all: boolean;
  /** A plugin host binary is installed; without one nothing can run sandboxed. */
  host_found: boolean;
}

/** A hosted plugin device running now (`GET /api/plugins/running`). */
export interface RunningPlugin {
  device: Id;
  kind: string;
  /** Samples, as of its last activation. */
  latency: number;
  /** It has an editor that can be shown on this system. */
  has_editor: boolean;
  editor_open: boolean;
  /** Runs in a host process of its own (`studio_host::sandbox`). */
  sandboxed: boolean;
  pid: number | null;
  /** Its host exited or stopped answering: bypassed until reloaded. */
  crashed: boolean;
  /** It stopped answering (rather than exiting). */
  hung: boolean;
}

/** Step input: notes and chords played while not recording land in `clip` at `cursor`. */
export interface StepInput {
  clip: Id;
  /** Beats from the clip's start. */
  cursor: Beats;
  /** How far the cursor moves per step, in beats. */
  step: Beats;
  /** Note length as a share of the step. */
  gate: number;
}

/** A folder of the sample browser (studio-library `index::Place`). */
export interface BrowserPlace {
  name: string;
  path: string;
  /** The library and the imported samples: always there. */
  builtin: boolean;
}

/** One indexed file of the sample browser (studio-library `index::Entry` + `favourite`). */
export interface BrowserEntry {
  path: string;
  place: string;
  /** Path inside the place, `/`-separated. */
  rel: string;
  name: string;
  kind: "audio" | "midi";
  size: number;
  /** Seconds since the Unix epoch. */
  modified: number;
  seconds: number;
  sample_rate: number;
  channels: number;
  bpm?: number;
  /** "C", "Am", "F#m", ... */
  key?: string;
  loop: boolean;
  tags: string[];
  /** The user's own tags (studio-library `Entry::user_tags`). */
  user_tags?: string[];
  /** From GET /api/browser/similar: how unlike the sample asked about (0 = alike). */
  distance?: number;
  category: string;
  favourite: boolean;
}

/** GET /api/browser/status (studio-library `index::Status`). */
export interface BrowserStatus {
  files: number;
  scanning: boolean;
  library_done: number;
  library_total: number;
  revision: number;
  /** New or changed files the running scan analyses (0 when idle). */
  analysing_done: number;
  analysing_total: number;
}

/** GET /api/browser/search query. */
export interface BrowserQuery {
  text?: string;
  tags?: string[];
  place?: string;
  folder?: string;
  category?: string;
  kind?: "audio" | "midi";
  loops?: boolean;
  bpm_min?: number;
  bpm_max?: number;
  key?: string;
  favourites?: boolean;
  sort?: "name" | "bpm" | "key" | "seconds" | "modified" | "path" | "taste";
  offset?: number;
  limit?: number;
}

/** GET /api/browser/thumb: a small waveform, `min`/`max` per bucket in -1..1. */
export interface BrowserThumb {
  seconds: number;
  min: number[];
  max: number[];
}

/** The live path's performance profile (`GET /api/profile`, mirrors `studio-engine`'s profile). */
export type PerformanceProfile = "draft" | "balanced" | "quality" | "precise";

export interface ProfileStatus {
  profile: PerformanceProfile;
  knobs: {
    returns_sleep: boolean;
    ui_fps: number | null;
    voice_cap: number | null;
    oversampling_cap: number | null;
    noise_while_stopped: boolean;
    spectrum_when_hidden: boolean;
    meter_hz: number;
    transport_hz: number;
    buffer_frames: number;
  };
  profiles: PerformanceProfile[];
  /** On a change: the profile it was. */
  before?: PerformanceProfile;
  saved?: boolean;
  save_error?: string;
}

// Soundbank library (studio-soundbank, studio-core `SoundbankLink`, routes/soundbanks.rs).

export type SoundbankFormat = "sf2" | "sfz" | "wav_folder";
/** `available`: in the catalog, not on disk. `missing`: known, but its file is gone. */
export type SoundbankState = "available" | "downloaded" | "linked" | "missing";

/** A bank a project links to (mirrors `studio_core::SoundbankLink`). */
export interface SoundbankLink {
  id: string;
  name: string;
  format: SoundbankFormat;
  file: string;
  source_url?: string;
  sha256?: string;
  size_bytes?: number;
  licence_id: string;
  licence_name?: string;
  licence_url?: string;
  attribution?: string;
}

/** How the scraper judged a licence: `open` may be downloaded (with a direct link), `restricted` and `unclear` are links to the source. */
export type LicenceClass = "open" | "restricted" | "unclear";

/** Set on a bank the scraper found (`studio_soundbank::Discovery`). */
export interface SoundbankDiscovery {
  /** The source's id (`freepats`, `musical-artifacts`, `sfz-instruments`). */
  source: string;
  /** The page that describes the bank. */
  page: string;
  class: LicenceClass;
  /** The page and the line the licence was judged from (the line is empty when nothing was found). */
  evidence: { page: string; line: string };
  /** The download link the source gave, even when the studio will not offer it. */
  download_url?: string;
  /** Unix seconds. */
  found_at: number;
  last_seen: number;
}

/** One bank as `list_soundbanks` answers. */
export interface Soundbank {
  id: string;
  name: string;
  family: string;
  format: SoundbankFormat;
  file: string;
  state: SoundbankState;
  /** A redistributable licence and a source: `download_soundbank` may fetch it. */
  downloadable: boolean;
  size_bytes: number;
  licence: { id: string; name: string; url: string; redistributable: boolean };
  attribution: string;
  source_url: string | null;
  linked_path: string | null;
  /** Ships with the app: always on disk, cannot be removed. */
  bundled?: boolean;
  homepage: string;
  notes: string;
  tags: string[];
  /** Null for a bank that is not a scraper candidate. */
  discovery: SoundbankDiscovery | null;
}

export interface SoundbankList {
  count: number;
  soundbanks: Soundbank[];
}

export type SoundbankLinkState = "ok" | "missing" | "changed";

export interface SoundbankLinkStatus {
  id: string;
  name: string;
  state: SoundbankLinkState;
  /** Whether "fetch again" can work. */
  can_fetch: boolean;
  message: string;
}

export type SoundbankProgress =
  | { state: "running"; stage: string; bytes: number; total: number | null }
  | { state: "done" }
  | { state: "failed"; error: string };

/** One source's result in a discovery run (`studio_soundbank::SourceReport`). */
export interface DiscoveryReport {
  source: string;
  name: string;
  status: "ok" | "partial" | "failed";
  pages: number;
  from_cache: number;
  found: number;
  added: number;
  updated: number;
  unchanged: number;
  removed: number;
  skipped: number;
  open: number;
  restricted: number;
  unclear: number;
  downloadable: number;
  errors: string[];
  at: number;
}

export type DiscoveryProgress =
  | { state: "running"; source: string; done: number; total: number }
  | { state: "done"; reports: DiscoveryReport[] }
  | { state: "failed"; error: string };

export interface SoundbankStatus {
  links: SoundbankLinkStatus[];
  problems: number;
  downloads: { id: string; progress: SoundbankProgress }[];
  /** The latest discovery run of this session; null before the first. */
  discovery: DiscoveryProgress | null;
}

/** A place discovery reads (`soundbank_sources`). */
export interface DiscoverySource {
  id: string;
  name: string;
  site: string;
  about: string;
  last_run: DiscoveryReport | null;
}

export interface SoundbankCredits {
  credits: { id: string; name: string; licence_id: string; licence_name: string; licence_url: string; attribution: string; source_url: string; required: boolean }[];
  text: string;
}
