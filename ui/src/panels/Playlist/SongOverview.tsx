import { useEffect, useRef } from "react";
import type { Clip, Marker, Track } from "../../api/types";
import { onFrame } from "../../components";
import { glideX } from "../../lib/frameWrite";
import { currentBeat, useStudio } from "../../store";
import { tempoAt } from "../Transport/clock";
import { palette } from "./draw";
import { overviewLanes, ovX, scrollForDrag, scrollForPress, viewportBox, type OverviewScale } from "./overview";

/** Strip height, px. */
export const OVERVIEW_H = 26;

interface Props {
  width: number;
  /** Beats the playlist scrolls over (the song plus room after it). */
  beats: number;
  scrollX: number;
  /** Visible width of the lanes, px. */
  viewW: number;
  pxPerBeat: number;
  tracks: readonly Track[];
  clips: readonly Clip[];
  markers: readonly Marker[];
  loop: [number, number] | null;
  onScroll: (scrollX: number) => void;
  /** Double-click: fit the song in view. */
  onFit: () => void;
}

/**
 * The whole arrangement in one strip under the playlist: each track's clips in its colour, the
 * markers, the loop region and the playhead, with the visible part as a box. Drag the box to
 * scroll, press elsewhere to jump there, double-click to fit the song.
 */
export function SongOverview(props: Props) {
  const { width, beats, scrollX, viewW, pxPerBeat, tracks, clips, markers, loop, onScroll, onFit } = props;
  const ref = useRef<HTMLCanvasElement>(null);
  const head = useRef<HTMLDivElement>(null);
  const scale: OverviewScale = { width, beats };
  const box = viewportBox(scrollX, viewW, pxPerBeat, scale);
  // A theme change repaints the strip in the new colours.
  const theme = useStudio((s) => s.ui.theme);

  useEffect(() => {
    const c = ref.current;
    const ctx = c?.getContext("2d");
    if (!c || !ctx || width <= 0) return;
    const dpr = window.devicePixelRatio || 1;
    c.width = Math.round(width * dpr);
    c.height = Math.round(OVERVIEW_H * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const p = palette();
    const s: OverviewScale = { width, beats };
    ctx.fillStyle = p.bg;
    ctx.fillRect(0, 0, width, OVERVIEW_H);
    if (loop) {
      ctx.fillStyle = p.loop;
      ctx.fillRect(ovX(loop[0], s), 0, ovX(loop[1], s) - ovX(loop[0], s), OVERVIEW_H);
    }
    // Clips, one thin lane per track (tracks share lanes when there are many).
    const lanes = overviewLanes(tracks.length, OVERVIEW_H - 4);
    const laneH = (OVERVIEW_H - 4) / lanes;
    const row = new Map(tracks.map((t, i) => [t.id, i]));
    for (const c of clips) {
      const i = row.get(c.track);
      if (i === undefined) continue;
      const t = tracks[i];
      const x0 = ovX(c.start, s);
      const x1 = ovX(c.start + c.length, s);
      ctx.fillStyle = t.color || p.accent;
      ctx.globalAlpha = t.mute ? 0.3 : 0.85;
      ctx.fillRect(x0, 2 + (i % lanes) * laneH, Math.max(1, x1 - x0 - 0.5), Math.max(1, laneH - 0.5));
    }
    ctx.globalAlpha = 1;
    for (const m of markers) {
      ctx.fillStyle = m.color || p.marker;
      ctx.fillRect(Math.round(ovX(m.beat, s)), 0, 1, OVERVIEW_H);
    }
  }, [width, beats, tracks, clips, markers, loop, theme]);

  // The playhead moves every frame without repainting the strip.
  useEffect(
    () =>
      onFrame(() => {
        const st = useStudio.getState();
        const b = currentBeat();
        const v = st.transport.playing && beats > 0 ? (tempoAt(b, st.project?.tempo_bpm ?? 120, st.project?.tempo_changes) / 60_000) * (width / beats) : 0;
        glideX(head.current, ovX(b, { width, beats }), v);
        return st.transport.playing ? undefined : false;
      }, head.current?.parentElement),
    [width, beats],
  );

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const left = el.getBoundingClientRect().left;
    const from = scrollX;
    const first = scrollForPress(e.clientX - left, box, scale, pxPerBeat);
    onScroll(first.scrollX);
    const move = (ev: PointerEvent) => onScroll(scrollForDrag(ev.clientX - left, first.grab, scale, pxPerBeat));
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", cancel);
    };
    const cancel = () => {
      up();
      onScroll(from);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", cancel);
  };

  return (
    <div
      className="pl-overview"
      style={{ height: OVERVIEW_H }}
      data-testid="song-overview"
      title="Song overview: drag the box to scroll, click to jump, double-click to fit the song"
      onPointerDown={onPointerDown}
      onDoubleClick={onFit}
    >
      <canvas ref={ref} style={{ width, height: OVERVIEW_H }} />
      <div className="pl-overview-head" ref={head} />
      <div className="pl-overview-box" style={{ transform: `translateX(${box.x}px)`, width: box.w }} />
    </div>
  );
}
