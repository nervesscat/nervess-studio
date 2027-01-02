// The computer keyboard as piano (FL / Ableton habit). Two rows from A: the home row plays the
// white keys and the row above the black ones, from C to the E an octave up. Z / X shift the
// octave, C / V the velocity. Keys are read by their physical position (`code`), so the layout
// is the same on QWERTZ and AZERTY keyboards.

import { isTextTarget } from "../shortcuts/keys";

/** Semitones above the octave's C, by key code. */
export const PIANO_KEYS: Readonly<Record<string, number>> = {
  KeyA: 0, // C
  KeyW: 1,
  KeyS: 2, // D
  KeyE: 3,
  KeyD: 4, // E
  KeyF: 5, // F
  KeyT: 6,
  KeyG: 7, // G
  KeyY: 8,
  KeyH: 9, // A
  KeyU: 10,
  KeyJ: 11, // B
  KeyK: 12, // C'
  KeyO: 13,
  KeyL: 14, // D'
  KeyP: 15,
  Semicolon: 16, // E'
};

export const OCTAVE_MIN = 0;
export const OCTAVE_MAX = 8;
export const VELOCITY_STEP = 0.1;
export const VELOCITY_MIN = 0.1;

export interface PianoSettings {
  /** The octave of the A key; C4 = MIDI 60. */
  octave: number;
  /** 0..1. */
  velocity: number;
}

export type PianoAction =
  | { kind: "note"; pitch: number }
  | { kind: "octave"; octave: number }
  | { kind: "velocity"; velocity: number };

/** What a key (by `code`) does under the settings, or null when it is not a piano key. */
export function pianoAction(code: string, s: PianoSettings): PianoAction | null {
  const semi = PIANO_KEYS[code];
  if (semi !== undefined) {
    const pitch = (s.octave + 1) * 12 + semi;
    return pitch >= 0 && pitch <= 127 ? { kind: "note", pitch } : null;
  }
  const clampOct = (o: number) => Math.min(OCTAVE_MAX, Math.max(OCTAVE_MIN, o));
  const clampVel = (v: number) => Math.round(Math.min(1, Math.max(VELOCITY_MIN, v)) * 100) / 100;
  switch (code) {
    case "KeyZ":
      return { kind: "octave", octave: clampOct(s.octave - 1) };
    case "KeyX":
      return { kind: "octave", octave: clampOct(s.octave + 1) };
    case "KeyC":
      return { kind: "velocity", velocity: clampVel(s.velocity - VELOCITY_STEP) };
    case "KeyV":
      return { kind: "velocity", velocity: clampVel(s.velocity + VELOCITY_STEP) };
  }
  return null;
}

/** "C4" for MIDI 60. */
export function noteName(pitch: number): string {
  const names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
  return `${names[((pitch % 12) + 12) % 12]}${Math.floor(pitch / 12) - 1}`;
}

export interface KeyEventLike {
  code: string;
  repeat: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey?: boolean;
  target: EventTarget | null;
}

export interface PianoHost {
  settings: () => PianoSettings;
  setSettings: (s: PianoSettings) => void;
  /** Sends a live note; `velocity` 0..1. */
  send: (pitch: number, velocity: number, on: boolean) => void;
}

/**
 * The key handling, without a DOM: `keydown` / `keyup` return true when they used the key (the
 * caller then stops it reaching the shortcuts). Each held key remembers the pitch it started, so
 * changing the octave while holding a note still releases the right one.
 */
export function createKeyboardPiano(host: PianoHost) {
  const held = new Map<string, number>();

  const ours = (e: KeyEventLike) =>
    !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && !isTextTarget(e.target);

  return {
    keydown(e: KeyEventLike): boolean {
      if (!ours(e)) return false;
      const a = pianoAction(e.code, host.settings());
      if (!a) return false;
      // Auto-repeat and keys already down are swallowed, never re-sent.
      if (e.repeat || held.has(e.code)) return true;
      const s = host.settings();
      if (a.kind === "note") {
        held.set(e.code, a.pitch);
        host.send(a.pitch, s.velocity, true);
      } else if (a.kind === "octave") {
        if (a.octave !== s.octave) host.setSettings({ ...s, octave: a.octave });
      } else if (a.velocity !== s.velocity) {
        host.setSettings({ ...s, velocity: a.velocity });
      }
      return true;
    },
    keyup(e: Pick<KeyEventLike, "code">): boolean {
      const pitch = held.get(e.code);
      if (pitch === undefined) return false;
      held.delete(e.code);
      host.send(pitch, 0, false);
      return true;
    },
    /** Note-offs for everything held (window blur, switching the piano off). */
    releaseAll() {
      for (const pitch of held.values()) host.send(pitch, 0, false);
      held.clear();
    },
    held: () => [...held.values()],
  };
}

export type KeyboardPiano = ReturnType<typeof createKeyboardPiano>;

/**
 * Listens on the window while on. Capture phase, so a piano key wins over the panel shortcuts
 * (S, M, T…) but only while the piano is on; text fields and modified keys pass through.
 */
export function installKeyboardPiano(piano: KeyboardPiano): () => void {
  const down = (e: KeyboardEvent) => {
    if (e.isComposing) return;
    if (piano.keydown(e)) {
      e.preventDefault();
      e.stopPropagation();
    }
  };
  const up = (e: KeyboardEvent) => {
    if (piano.keyup(e)) e.preventDefault();
  };
  const blur = () => piano.releaseAll();
  window.addEventListener("keydown", down, true);
  window.addEventListener("keyup", up, true);
  window.addEventListener("blur", blur);
  return () => {
    window.removeEventListener("keydown", down, true);
    window.removeEventListener("keyup", up, true);
    window.removeEventListener("blur", blur);
    piano.releaseAll();
  };
}

/** A note played on the computer keys. */
export interface PlayedKey {
  pitch: number;
  /** 0..1 */
  velocity: number;
  on: boolean;
}
const keyListeners = new Set<(k: PlayedKey) => void>();
/** Hears every note of the computer keys until the returned function is called (as `onMidiIn` does a keyboard's). */
export function onPlayedKey(listener: (k: PlayedKey) => void): () => void {
  keyListeners.add(listener);
  return () => void keyListeners.delete(listener);
}
export const playedKey = (k: PlayedKey) => keyListeners.forEach((l) => l(k));
