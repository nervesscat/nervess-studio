// Take lanes under a track row: one thin lane per take of the open clips, swipe to comp.

import { useRef, useState, type MouseEvent as RMouseEvent, type PointerEvent as RPointerEvent } from "react";
import type { Clip, Command, Id } from "../../api/types";
import { openContextMenu } from "../../overlays/ContextMenu/menu";
import { useStudio } from "../../store";
import { currentComp, laneTakes, playingComp, swipe, swipeCommand, swipeSpan } from "./comp";
import { laneMenu, renameTake } from "./takes";
import { beatToX, noteRange, xToBeat, type View } from "./geometry";

/** Height of one take lane, px. */
export const LANE_H = 14;
/** The px the lanes of these clips take under their row (0 for none). */
export const lanesHeight = (clips: readonly Clip[]) => {
  const n = Math.max(0, ...clips.map((c) => laneTakes(c).length));
  return n ? n * LANE_H + 2 : 0;
};
const laneName = (clip: Clip, i: number) => laneTakes(clip)[i]?.name || `Take ${i + 1}`;
/** The clip of a row with the most lanes: it names them. */
const namer = (clips: readonly Clip[]) => clips.reduce((a, c) => (laneTakes(c).length > laneTakes(a).length ? c : a), clips[0]);

interface Swipe {
  clip: Clip;
  take: Id;
  lane: number;
  a: number;
  x0: number;
  span: [number, number] | null;
}

interface LanesProps {
  /** The clips of one row whose lanes are open. */
  clips: Clip[];
  top: number;
  width: number;
  view: View;
  color: string;
  /** The snap step for a drag (Alt: free). */
  stepFor: (alt: boolean) => number;
  /** Sends a swipe's `comp_takes`. */
  onComp: (clip: Clip, cmd: Command) => void;
}

/** The lanes, drawn over the gap the row leaves under itself. */
export function TakeLanes({ clips, top, width, view, color, stepFor, onComp }: LanesProps) {
  const [drag, setDrag] = useState<Swipe | null>(null);
  const dragRef = useRef<Swipe | null>(null);
  const set = (s: Swipe | null) => {
    dragRef.current = s;
    setDrag(s);
  };
  const lanes = Math.max(0, ...clips.map((c) => laneTakes(c).length));
  const ppb = view.pxPerBeat;
  const local = (e: RMouseEvent<HTMLDivElement>) => e.clientX - e.currentTarget.getBoundingClientRect().left;

  const menu = (lane: number) => (e: RMouseEvent<HTMLDivElement>) => {
    const beat = xToBeat(local(e), view);
    const clip = clips.find((c) => laneTakes(c)[lane] && beat >= c.start && beat <= c.start + c.length);
    if (!clip) return;
    e.preventDefault();
    e.stopPropagation();
    openContextMenu(e.clientX, e.clientY, laneMenu(clip, laneTakes(clip)[lane]));
  };
  const down = (lane: number) => (e: RPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const x = local(e);
    const beat = xToBeat(x, view);
    const clip = clips.find((c) => laneTakes(c)[lane] && beat >= c.start && beat <= c.start + c.length);
    if (!clip) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    set({ clip, take: laneTakes(clip)[lane].id, lane, a: beat, x0: x, span: null });
  };
  const move = (e: RPointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d) return;
    const x = local(e);
    if (!d.span && Math.abs(x - d.x0) < 3) return;
    set({ ...d, span: swipeSpan(d.a, xToBeat(x, view), d.clip, stepFor(e.altKey)) });
  };
  const up = () => {
    const d = dragRef.current;
    set(null);
    if (!d?.span) return;
    const cmd = swipeCommand(d.clip, d.take, d.span);
    if (cmd) onComp(d.clip, cmd);
  };

  return (
    <div className="pl-takes" style={{ top, width, height: lanesHeight(clips) }} data-testid="take-lanes">
      {Array.from({ length: lanes }, (_, lane) => (
        <div
          key={lane}
          className="pl-take-lane"
          style={{ height: LANE_H }}
          onPointerDown={down(lane)}
          onPointerMove={move}
          onPointerUp={up}
          onPointerCancel={() => set(null)}
          onContextMenu={menu(lane)}
          data-hint="Drag: use this part (Alt: off the grid) · Right-click: rename, delete"
          title="Drag across a take to swipe that part into the comp (Alt: off the grid). Right-click: rename, delete"
        >
          {clips.map((c) => {
            const take = laneTakes(c)[lane];
            const x = beatToX(c.start, view);
            const w = c.length * ppb;
            if (!take || x > width || x + w < 0) return null;
            const mine = drag?.clip.id === c.id ? drag : null;
            const segs = mine?.span ? swipe(currentComp(c), mine.take, mine.span[0], mine.span[1], c.length) : playingComp(c);
            const notes = take.content.type === "midi" ? take.content.notes.filter((n) => n.start < c.length) : null;
            const [lo, hi] = noteRange(notes?.map((n) => n.pitch) ?? []);
            const playing = take.id === c.active_take;
            return (
              <div key={c.id} className={`pl-take-span${playing ? " is-playing" : ""}`} style={{ left: x, width: w, ["--take-color" as string]: color }}>
                {segs
                  .filter((s) => s.take === take.id)
                  .map((s) => (
                    <div key={s.start} className="pl-take-on" style={{ left: s.start * ppb, width: (s.end - s.start) * ppb }} />
                  ))}
                {notes === null && <div className="pl-take-audio" />}
                {notes?.map((n) => (
                  <div
                    key={n.id}
                    className="pl-take-note"
                    style={{
                      left: n.start * ppb,
                      width: Math.max(1, Math.min(n.length, c.length - n.start) * ppb - 1),
                      top: `${((hi - n.pitch) / Math.max(1, hi - lo + 1)) * 100}%`,
                    }}
                  />
                ))}
                {mine?.span && mine.lane === lane && (
                  <div className="pl-take-swipe" style={{ left: mine.span[0] * ppb, width: (mine.span[1] - mine.span[0]) * ppb }} />
                )}
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}

interface NamesProps {
  clips: Clip[];
  onClose: () => void;
}

/** The lanes' names, in the track list under the track's header: a click plays that take whole. */
export function TakeLaneNames({ clips, onClose }: NamesProps) {
  const run = useStudio((s) => s.run);
  const named = namer(clips);
  const lanes = laneTakes(named).length;
  const pick = (lane: number) => {
    const cmds = clips
      .map((c) => ({ c, t: laneTakes(c)[lane] }))
      .filter(({ c, t }) => t && t.id !== c.active_take)
      .map(({ c, t }): Command => ({ type: "select_take", clip: c.id, take: t.id }));
    if (cmds.length) void run(...cmds);
  };
  return (
    <div className="pl-take-names" style={{ height: lanesHeight(clips) }}>
      {Array.from({ length: lanes }, (_, lane) => {
        const playing = clips.some((c) => laneTakes(c)[lane]?.id === c.active_take);
        return (
          <div key={lane} className="pl-take-name-row" style={{ height: LANE_H }}>
            <button
              className={`pl-take-name${playing ? " is-playing" : ""}`}
              title="Play this take over the whole clip. Double-click: rename. Right-click: menu"
              onClick={() => pick(lane)}
              onDoubleClick={() => void renameTake(named, laneTakes(named)[lane])}
              onContextMenu={(e) => {
                e.preventDefault();
                openContextMenu(e.clientX, e.clientY, laneMenu(named, laneTakes(named)[lane]));
              }}
            >
              {laneName(named, lane)}
            </button>
            {lane === 0 && (
              <button className="pl-take-close" title="Hide the take lanes" onClick={onClose}>
                ✕
              </button>
            )}
          </div>
        );
      })}
    </div>
  );
}
