import { useEffect, useRef, useState } from "react";
import { onFrame } from "../../components";
import type { MeterChange, TempoChange } from "../../api/types";
import { writeText } from "../../lib/frameWrite";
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
  const lcdMain = useRef<HTMLCanvasElement>(null);
  const lcdSub = useRef<HTMLCanvasElement>(null);
  const theme = useStudio((s) => s.ui.theme);
  const [editing, setEditing] = useState<string | null>(null);
  const sigRef = useRef({ runs, bpm, changes });
  sigRef.current = { runs, bpm, changes };

  // The digits are drawn on canvases: changing text in the page every frame costs a layout and
  // a repaint of the whole window, a canvas only its own pixels. One canvas per line, so each
  // keeps its font (setting a canvas font parses it, every time). The (hidden) spans keep the text.
  useEffect(() => {
    const lines = [
      { cv: lcdMain.current, span: main.current },
      { cv: lcdSub.current, span: clock.current },
    ].map(({ cv, span }) => {
      const ctx = cv?.getContext("2d");
      if (!cv || !ctx || !span) return null;
      const s = getComputedStyle(span);
      const dpr = window.devicePixelRatio || 1;
      const w = cv.clientWidth;
      const h = cv.clientHeight;
      cv.width = Math.round(w * dpr);
      cv.height = Math.round(h * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.font = `${s.fontWeight} ${s.fontSize} ${s.fontFamily}`;
      ctx.fillStyle = s.color;
      ctx.textAlign = "right";
      ctx.textBaseline = "middle";
      if ("letterSpacing" in ctx) ctx.letterSpacing = s.letterSpacing === "normal" ? "0px" : s.letterSpacing;
      let shown = "";
      let spanAt = -Infinity;
      return (text: string, now: number, settle: boolean) => {
        // The hidden span (the text for tests and assistive tech) follows at 4 Hz while playing:
        // each change of its text costs a style recalculation and a layout.
        if (settle || now - spanAt >= 250) {
          spanAt = now;
          writeText(span, text);
        }
        if (text === shown) return;
        shown = text;
        ctx.clearRect(0, 0, w, h);
        // Past bar 999 the digits are drawn narrower rather than cut.
        ctx.fillText(text, w, h / 2 + 0.5, w);
      };
    });
    const [drawMain, drawSub] = lines;
    if (!drawMain || !drawSub) return undefined;
    return onFrame((now) => {
      const b = currentBeat();
      const { runs, bpm, changes } = sigRef.current;
      const playing = useStudio.getState().transport.playing;
      drawMain(formatPositionIn(runs, b), now, !playing);
      drawSub(formatClockAt(b, bpm, changes), now, !playing);
      return playing ? undefined : false;
    }, lcdMain.current);
  }, [editing === null, theme]);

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
      <canvas className="tp-lcd-digits tp-lcd-digits-main" ref={lcdMain} aria-hidden="true" />
      <canvas className="tp-lcd-digits tp-lcd-digits-sub" ref={lcdSub} aria-hidden="true" />
      <span className="tp-lcd-main" ref={main}>
        1:1:000
      </span>
      <span className="tp-lcd-sub" ref={clock}>
        0:00.00
      </span>
    </div>
  );
}
