import { useEffect, useRef } from "react";
import { midiIn } from "../../api/client";
import type { MidiInEvent } from "../../api/types";
import { onFrame } from "../../components";
import { describeMidiIn } from "../../panels/Input";
import { useStudio } from "../../store";

/** How long the light stays lit after a controller message, ms. */
const LIT_MS = 150;

/**
 * MIDI in, in the status bar: a light that flashes with every controller message (as a DAW's
 * MIDI indicator does), its tooltip the inputs connected and the last message. Click: the Input
 * tab. Hidden when the studio has no live input.
 */
export function MidiLed() {
  const available = useStudio((s) => s.ioAvailable === true);
  const ports = useStudio((s) => s.io?.midi_inputs);
  const setUi = useStudio((s) => s.setUi);
  const led = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const connected = (ports ?? []).filter((p) => p.connected).map((p) => p.name);
  const base = connected.length ? `MIDI in: ${connected.join(", ")}` : "MIDI in: no controller connected";

  useEffect(() => {
    let shown: MidiInEvent | null = null;
    return onFrame((now) => {
      const lit = midiIn.latest !== null && now - midiIn.at < LIT_MS;
      led.current?.classList.toggle("is-lit", lit);
      if (midiIn.latest !== shown && btn.current) {
        shown = midiIn.latest;
        btn.current.title = `${base}${shown ? `\nLast: ${describeMidiIn(shown)}` : ""}\nClick: the Input tab`;
      }
      // Lit: keep going until it goes out. Dark: settled until the next MIDI message wakes it.
      return lit ? undefined : false;
    });
  }, [base]);

  if (!available) return null;
  return (
    <button
      ref={btn}
      className="status-seg status-midi"
      title={`${base}\nClick: the Input tab`}
      aria-label="MIDI input activity"
      onClick={() => setUi({ bottomOpen: true, bottomTab: "input" })}
    >
      <span ref={led} className="status-midi-led" aria-hidden />
      MIDI
    </button>
  );
}
