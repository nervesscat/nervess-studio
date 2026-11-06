import { useEffect, useRef, useState } from "react";
import { onFrame } from "../../components";
import type { TempoChange } from "../../api/types";
import { formatPosition, parsePosition, type TimeSig } from "../../lib/time";
import { currentBeat, useStudio } from "../../store";
import { formatClockAt, parseClock, secondsToBeats } from "./clock";

const NO_CHANGES: TempoChange[] = [];

/**
 * The bars:beats:ticks display with clock time (through the tempo map); click to type a position
 * ("5:3:120") or a clock time ("1:23.5s", "83s", "1m23s") and seek there.
 */
export function Position({ sig, bpm }: { sig: TimeSig; bpm: number }) {
  const changes = useStudio((s) => s.project?.tempo_changes ?? NO_CHANGES);
  const main = useRef<HTMLSpanElement>(null);
  const clock = useRef<HTMLSpanElement>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const sigRef = useRef({ sig, bpm, changes });
  sigRef.current = { sig, bpm, changes };

  useEffect(
    () =>
      onFrame(() => {
        const b = currentBeat();
        const { sig, bpm, changes } = sigRef.current;
        if (main.current) main.current.textContent = formatPosition(b, sig);
        if (clock.current) clock.current.textContent = formatClockAt(b, bpm, changes);
      }),
    [editing === null],
  );

  if (editing !== null) {
    const done = (ok: boolean) => {
      const secs = ok ? parseClock(editing) : null;
      const b = !ok ? null : secs !== null ? Math.max(0, secondsToBeats(secs, bpm, changes)) : parsePosition(editing, sig);
      if (b !== null) void useStudio.getState().seek(b);
      setEditing(null);
    };
    return (
      <div className="tp-lcd is-editing">
        <input
          autoFocus
          value={editing}
          onChange={(e) => setEditing(e.target.value)}
          onFocus={(e) => e.target.select()}
          onBlur={() => done(true)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") done(true);
            if (e.key === "Escape") done(false);
          }}
        />
      </div>
    );
  }
  return (
    <div
      className="tp-lcd"
      title="Position (bars:beats:ticks) and clock time. Click to type a position (5:3:120) or a time (1:23.5s)."
      onClick={() => setEditing(formatPosition(currentBeat(), sig))}
    >
      <span className="tp-lcd-main" ref={main}>
        1:1:000
      </span>
      <span className="tp-lcd-sub" ref={clock}>
        0:00.00
      </span>
    </div>
  );
}
