import { useEffect, useRef, useState } from "react";
import { onFrame } from "../../components";
import { formatClock, formatPosition, parsePosition, type TimeSig } from "../../lib/time";
import { currentBeat, useStudio } from "../../store";

/** The bars:beats:ticks display with clock time; click to type a position and seek there. */
export function Position({ sig, bpm }: { sig: TimeSig; bpm: number }) {
  const main = useRef<HTMLSpanElement>(null);
  const clock = useRef<HTMLSpanElement>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const sigRef = useRef({ sig, bpm });
  sigRef.current = { sig, bpm };

  useEffect(
    () =>
      onFrame(() => {
        const b = currentBeat();
        const { sig, bpm } = sigRef.current;
        if (main.current) main.current.textContent = formatPosition(b, sig);
        if (clock.current) clock.current.textContent = formatClock(b, bpm);
      }),
    [editing === null],
  );

  if (editing !== null) {
    const done = (ok: boolean) => {
      const b = ok ? parsePosition(editing, sig) : null;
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
      title="Position (bars:beats:ticks). Click to type one."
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
