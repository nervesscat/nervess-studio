// What is being recorded, while it is: a block on every armed track that grows with the playhead
// from where the recording started. The clip itself only arrives when the recording stops.

import { useEffect, useRef } from "react";
import type { Track } from "../../api/types";
import { onFrame, wakeFrames } from "../../components";
import { currentBeat, useStudio } from "../../store";
import { beatToX, rowTop, type View } from "./geometry";

/**
 * The stretch the recording covers at `beat`: from its start, or from the loop's once the loop has
 * taken the playhead back before it (`looped`; before the first pass that is the pre-roll); cut to
 * the punch region. Null while there is nothing yet.
 */
export function recordedSpan(
  start: number,
  beat: number,
  loop: readonly [number, number] | null | undefined,
  punch: readonly [number, number] | null | undefined,
  looped = true,
): [number, number] | null {
  let from = beat < start && loop && looped ? loop[0] : start;
  let to = beat;
  if (punch) {
    from = Math.max(from, punch[0]);
    to = Math.min(to, punch[1]);
  }
  return to > from ? [from, to] : null;
}

export function RecordingBlocks({ tracks, view, height }: { tracks: readonly Track[]; view: View; height: number }) {
  const start = useStudio((s) => (s.io?.state === "recording" ? s.io.record_start : null));
  const punch = useStudio((s) => s.io?.settings.punch);
  const loop = useStudio((s) => s.project?.loop_region);
  const box = useRef<HTMLDivElement>(null);
  const live = useRef({ view, loop, punch });
  live.current = { view, loop, punch };
  useEffect(() => {
    if (start === null) return undefined;
    let begun = false;
    const stop = onFrame(() => {
      const el = box.current;
      if (!el) return false;
      const { view: v, loop: l, punch: p } = live.current;
      const beat = currentBeat();
      begun ||= beat >= start;
      const span = recordedSpan(start, beat, l, p, begun);
      const x = span ? beatToX(span[0], v) : 0;
      el.style.left = `${x}px`;
      el.style.width = `${span ? beatToX(span[1], v) - x : 0}px`;
      return undefined;
    });
    wakeFrames();
    return stop;
  }, [start]);
  if (start === null) return null;
  return (
    <div className="pl-recording" ref={box}>
      {tracks.map((t, row) => {
        const top = rowTop(row, view);
        if (!t.armed || top > height || top + view.trackH < 0) return null;
        return (
          <div key={t.id} className="pl-rec-block" data-testid="recording-block" style={{ top: top + 2, height: view.trackH - 4 }}>
            Recording
          </div>
        );
      })}
    </div>
  );
}
