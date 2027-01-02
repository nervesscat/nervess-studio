import { useEffect } from "react";
import { api } from "../../api/client";
import { createKeyboardPiano, installKeyboardPiano, noteName, playedKey } from "../../lib/keyboardPiano";
import { liveNoteTrack } from "../../lib/io";
import { useStudio } from "../../store";

const st = useStudio.getState;

/** The computer keyboard as piano: the toggle, the octave / velocity readout, and the listener. */
export function PianoKeys() {
  const { on, octave, velocity } = useStudio((s) => s.pianoKeys);
  const available = useStudio((s) => s.ioAvailable === true);

  useEffect(() => {
    if (!on || !available) return;
    const piano = createKeyboardPiano({
      settings: () => st().pianoKeys,
      setSettings: ({ octave, velocity }) => st().setPianoKeys({ octave, velocity }),
      send: (pitch, velocity, noteOn) => {
        playedKey({ pitch, velocity, on: noteOn });
        const s = st();
        const track = liveNoteTrack(s.project, s.selectedTrack);
        api.io.note({ pitch, velocity, on: noteOn, ...(track !== undefined ? { track } : {}) }).catch(() => {});
      },
    });
    return installKeyboardPiano(piano);
  }, [on, available]);

  if (!available) return null;
  const base = (octave + 1) * 12;
  return (
    <>
      <button
        className={`tp-btn${on ? " on" : ""}`}
        aria-pressed={on}
        title={
          on
            ? "Computer keyboard plays notes (A W S E D F T G Y H U J K O L P ;). Z/X octave, C/V velocity. Click to stop."
            : "Play notes from the computer keyboard (to the armed instrument tracks, else the selected track)"
        }
        onClick={() => st().setPianoKeys({ on: !on })}
      >
        ⌨
      </button>
      {on && (
        <span className="tp-piano" title="Octave of A (Z/X) · velocity (C/V)">
          <span>{noteName(base)}</span>
          <span>v{Math.round(velocity * 127)}</span>
        </span>
      )}
    </>
  );
}
