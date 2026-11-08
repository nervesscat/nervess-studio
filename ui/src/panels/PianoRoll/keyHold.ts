/**
 * The piano roll's keyboard column plays the key the pointer holds: one note sounds at a time,
 * a drag across the keys moves it, and letting go releases it. `send` starts (on) or stops
 * (off) a note on the clip's track.
 */
export function keyHold(send: (pitch: number, on: boolean) => void) {
  let held: number | null = null;
  return {
    /** Sound `pitch`, releasing the key held before it. Pressing the held key again does nothing. */
    press(pitch: number) {
      if (pitch === held) return;
      if (held !== null) send(held, false);
      held = pitch;
      send(pitch, true);
    },
    /** Release the held key, if any. */
    release() {
      if (held === null) return;
      const pitch = held;
      held = null;
      send(pitch, false);
    },
    /** The pitch sounding now, or null. */
    held: () => held,
  };
}
