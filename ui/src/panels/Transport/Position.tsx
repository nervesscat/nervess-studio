import { useEffect, useRef, useState } from "react";
import { onFrame } from "../../components";
import type { MeterChange, TempoChange } from "../../api/types";
import { formatPositionIn, meterRuns, parsePositionIn } from "../../lib/meter";
import type { TimeSig } from "../../lib/time";
import { currentBeat, useStudio } from "../../store";
import { formatClockAt, parseClock, secondsToBeats } from "./clock";

const NO_CHANGES: TempoChange[] = [];
const NO_METERS: MeterChange[] = [];

/**
 * The bars:beats:ticks display with clock time (through the tempo map); click to type a position
 * ("5:3:120") or a clock time ("1:23.5s", "83s", "1m23s") and seek there.
 */
export function Position({ sig, bpm }: { sig: TimeSig; bpm: number }) {
  const changes = useStudio((s) => s.project?.tempo_changes ?? NO_CHANGES);
  const meters = useStudio((s) => s.project?.meter_changes ?? NO_METERS);
  const runs = meterRuns(sig, meters);
  const main = useRef<HTMLSpanElement>(null);
  const clock = useRef<HTMLSpanElement>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const sigRef = useRef({ runs, bpm, changes });
  sigRef.current = { runs, bpm, changes };

  useEffect(
    () =>
      onFrame(() => {
        const b = currentBeat();
        const { runs, bpm, changes } = sigRef.current;
        if (main.current) main.current.textContent = formatPositionIn(runs, b);
        if (clock.current) clock.current.textContent = formatClockAt(b, bpm, changes);
      }),
    [editing === null],
  );

  if (editing !== null) {
    const done = (ok: boolean) => {
      const secs = ok ? parseClock(editing) : null;
      const b = !ok ? null : secs !== null ? Math.max(0, secondsToBeats(secs, bpm, changes)) : parsePositionIn(runs, editing);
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
      onClick={() => setEditing(formatPositionIn(runs, currentBeat()))}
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
