import { describe, expect, it } from "vitest";
import { createKeyboardPiano, noteName, pianoAction, type KeyEventLike, type PianoSettings } from "./keyboardPiano";

const key = (code: string, extra: Partial<KeyEventLike> = {}): KeyEventLike => ({
  code,
  repeat: false,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  target: null,
  ...extra,
});

function setup(start: PianoSettings = { octave: 4, velocity: 0.8 }) {
  let s = start;
  const sent: [number, number, boolean][] = [];
  const piano = createKeyboardPiano({
    settings: () => s,
    setSettings: (n) => (s = n),
    send: (p, v, on) => sent.push([p, v, on]),
  });
  return { piano, sent, settings: () => s };
}

describe("keyboard piano", () => {
  it("maps the two rows from A to C..E' of the octave", () => {
    const s = { octave: 4, velocity: 1 };
    const codes = ["KeyA", "KeyW", "KeyS", "KeyE", "KeyD", "KeyF", "KeyT", "KeyG", "KeyY", "KeyH", "KeyU", "KeyJ", "KeyK", "KeyO", "KeyL", "KeyP", "Semicolon"];
    expect(codes.map((c) => pianoAction(c, s))).toEqual(codes.map((_, i) => ({ kind: "note", pitch: 60 + i })));
    expect(pianoAction("KeyQ", s)).toBeNull();
    expect(noteName(60)).toBe("C4");
  });

  it("sends note on once (no repeats) and note off with the pitch it started", () => {
    const { piano, sent, settings } = setup();
    expect(piano.keydown(key("KeyA"))).toBe(true);
    expect(piano.keydown(key("KeyA", { repeat: true }))).toBe(true);
    // Octave up while holding: the held note still releases as C4.
    piano.keydown(key("KeyX"));
    expect(settings().octave).toBe(5);
    piano.keyup(key("KeyA"));
    piano.keydown(key("KeyA"));
    expect(sent).toEqual([
      [60, 0.8, true],
      [60, 0, false],
      [72, 0.8, true],
    ]);
  });

  it("clamps octave and velocity", () => {
    const { piano, settings } = setup({ octave: 0, velocity: 0.95 });
    piano.keydown(key("KeyZ"));
    piano.keyup(key("KeyZ"));
    expect(settings().octave).toBe(0);
    piano.keydown(key("KeyV"));
    piano.keyup(key("KeyV"));
    piano.keydown(key("KeyV"));
    expect(settings().velocity).toBe(1);
    const low = setup({ octave: 4, velocity: 0.15 });
    low.piano.keydown(key("KeyC"));
    expect(low.settings().velocity).toBe(0.1);
  });

  it("leaves modified keys and text fields alone, and releases everything on blur", () => {
    const { piano, sent } = setup();
    expect(piano.keydown(key("KeyS", { ctrlKey: true }))).toBe(false);
    expect(piano.keydown(key("KeyR", { shiftKey: true }))).toBe(false);
    const input = { tagName: "INPUT", type: "text", isContentEditable: false } as unknown as EventTarget;
    expect(piano.keydown(key("KeyA", { target: input }))).toBe(false);
    expect(sent).toEqual([]);
    piano.keydown(key("KeyA"));
    piano.keydown(key("KeyD"));
    piano.releaseAll();
    expect(sent.filter(([, , on]) => !on).map(([p]) => p)).toEqual([60, 64]);
    expect(piano.held()).toEqual([]);
  });
});
