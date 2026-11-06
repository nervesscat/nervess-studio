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
  next_id: Id;
  revision?: number;
  can_undo?: boolean;
  can_redo?: boolean;
}

export type TrackKind = "instrument" | "audio";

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
}

export interface Bus {
  volume_db: number;
  pan: number;
  effects: Device[];
}

export interface Device {
  id: Id;
  kind: string;
  name: string;
  params: Record<string, number>;
  /** String values that are not numbers, e.g. a sampler's "sample" path. */
  data: Record<string, string>;
  bypass: boolean;
}

export interface Clip {
  id: Id;
  track: Id;
  name: string;
  start: Beats;
  length: Beats;
  content: ClipContent;
}

export type ClipContent =
  | { type: "midi"; notes: Note[] }
  | { type: "audio"; source: string; offset_seconds: number; gain_db: number };

export interface Note {
  id: Id;
  pitch: number;
  start: Beats;
  length: Beats;
  velocity: number;
}

export interface NoteSpec {
  pitch: number;
  start: Beats;
  length: Beats;
  velocity?: number;
}

/** A command as the studio takes it: `type` plus its fields (see command.rs). */
export type Command = { type: string; [field: string]: unknown };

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
}

export interface ActionEntry {
  seq: number;
  at_ms: number;
  actor: { kind: "human" | "agent"; name: string };
  source: "ui" | "mcp" | "api" | "script";
  action: "command" | "rejected" | "undo" | "redo" | "event";
  command?: Command;
  error?: string;
  what?: string;
  project: string;
  tempo_bpm: number;
}

/** Peak levels per channel, linear (1.0 = 0 dBFS), as the studio streams them over /ws. */
export type StereoLevel = [number, number];

export interface MeterFrame {
  /** By track id (as a string key). */
  tracks: Record<string, StereoLevel>;
  master: StereoLevel;
}
