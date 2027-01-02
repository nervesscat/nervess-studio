import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { flushSync } from "react-dom";
import type { AutomationLane, AutomationPoint, Clip, Command, Id, Marker, Track } from "../../api/types";
import { onFrame, wakeFrames } from "../../components";
import { glideX } from "../../lib/frameWrite";
import { addDevice, isDeviceDrag, readDevicePayload } from "../../lib/devices";
import { importFiles, isFileDrag } from "../../lib/files";
import { peaksFor, peaksVersion as peaksVersionNow, subscribePeaks } from "../../lib/peaks";
import { isSampleDrag, placeSample, readSamplePayload } from "../Browser/samples";
import { beatsPerBar, SNAP_OPTIONS, snapStep, snapTo, type SnapId } from "../../lib/time";
import { useShortcuts } from "../../shortcuts";
import { bindKeys, PLAYLIST_KEYS } from "../../shortcuts/keymap";
import { currentBeat, useStudio } from "../../store";
import { drawLanes, drawRuler, LOOP_STRIP, takeBadge, type ClipDraw, type OverviewBar } from "./draw";
import { recordedClips, takeEntries, takeMenu, toggleSelectedLanes, type LanesToggle } from "./takes";
import { laneTakes } from "./comp";
import { lanesHeight, TakeLaneNames, TakeLanes } from "./TakeLanes";
import {
  beatToX,
  clipsInRect,
  hitClip,
  loopFrom,
  moveDelta,
  rowsThatFit,
  resizeLength,
  trimStart,
  yToGain,
  clipRect,
  gapsAbove,
  rowTop,
  songEnd,
  TRACK_H,
  xToBeat,
  yToRow,
  zoomAt,
  type Rect,
  type View,
} from "./geometry";
import { setCurve } from "../../automation/model";
import { onAnotherSong } from "../../lib/anotherSong";
import { pastePlan, pasteTarget, tracksHere, type CopiedTrack } from "./clipboard";
import { PEAK_LEVELS } from "./waveform";
import { holdsNoNotes, nothingPicked, type EditKey } from "../../lib/nothingPicked";
import { toast } from "../../overlays/toasts";
import { copied } from "../../lib/copied";
import { canSplit, splitCommand } from "./edit";
import { clipMenu, joinCommands, laneMenu } from "./menus";
import type { RunAudioTool } from "./audioToolMenu";
import { runAudioTool } from "../../lib/audioTools";
import { fadeDrag, fadeOf, hitFadeHandle } from "./fades";
import { fadeCommand, type FadeEdge } from "../AudioClip/geometry";
import { openContextMenu, SEPARATOR } from "../../overlays/ContextMenu";
import { anotherSong } from "../../layout/songView";
import { renameSelected } from "./renameSelected";
import { notePlaylistScroll, playlistScrollIn } from "../../layout/songPlace";
import { hitMarker, MARKER_STRIP, neighbourMarker, nextMarkerColor, sectionAt, withMarkerAt } from "./markers";
import { RecordingBlocks } from "./RecordingBlocks";
import { SongOverview } from "./SongOverview";
import { ArrangerLane } from "./ArrangerLane";
import { ARRANGER_H } from "./arranger";
import { TempoLane } from "./TempoLane";
import { rippleDelete, rippleResize } from "./ripple";
import { tempoAt } from "../Transport/clock";
import { barLength, formatPositionIn, meterRuns, snapInMeter, stepInMeter } from "../../lib/meter";
import { TEMPO_H } from "./tempoLane";
import { descendants, reorderCommands, silencedTracks, trackRows, ungroupCommands } from "./groups";
import { TrackHeader } from "./TrackHeader";
import { secondPress } from "../../automation/model";
import { askPointValue } from "../../automation/askValue";
import { AutomationLanes } from "../../automation/AutomationLanes";
import { LANE_HINT } from "../../automation/hint";
import { AutomationAddHeader, AutomationLaneHeader } from "./AutomationHeader";
import { describeTarget, displayRows, dragCurve, hitPoint, segmentAt, laneCounts, movePoint, tidyPoint, valueToY, yToValue, type LaneRange } from "./automation";
import { drawAutomation, type AutomationDraw } from "./drawAutomation";
import { focusArea } from "../../layout/focus";
import "./playlist.css";
import { tip, useShortcutTips } from "../../shortcuts/tip";
import { Icon } from "../../components/Icon";
import { Connecting, EmptyState } from "../../components/EmptyState";
import { askConfirm, askText } from "../../overlays/questions";
import { useEdgeScroll } from "../../lib/edgeScroll";
import { usePressed } from "../../lib/usePressed";
import { deleteTrackAsk } from "../../lib/deleteTrack";

/** How many times another song was opened on this page. */
let songsOpened = 0;
onAnotherSong(() => void songsOpened++);

const RULER_H = 28 + MARKER_STRIP;
const HEADER_W = 268;
/** Room after the last clip, in bars. */
const TAIL_BARS = 32;

type Gesture =
  | { kind: "move"; grabbed: Clip; x0: number; y0: number; copy: boolean; moved: boolean; toggle: boolean }
  | { kind: "resize"; grabbed: Clip; x0: number; step: number }
  | { kind: "trim"; grabbed: Clip; x0: number; step: number }
  | { kind: "gain"; grabbed: Clip; row: number }
  | { kind: "fade"; grabbed: Clip; edge: FadeEdge }
  | { kind: "marquee"; x0: number; y0: number; additive: Id[] }
  /** `to`: the beat last sent. */
  | { kind: "seek"; to: number }
  | { kind: "pan"; x: number; y: number; scrollX: number; scrollY: number }
  | { kind: "loop"; anchor: number }
  | { kind: "loop-move"; b0: number; region: [number, number] }
  | { kind: "loop-edge"; edge: 0 | 1; region: [number, number] }
  | { kind: "reorder"; track: Id; from: number; y0: number }
  | { kind: "marker"; marker: Marker; x0: number; moved: boolean }
  | { kind: "auto"; lane: AutomationLane; index: number; range: LaneRange; row: number; moved: boolean; /** A new point, added when it is let go. */ added?: boolean }
  | { kind: "auto-curve"; lane: AutomationLane; index: number; y0: number; moved: boolean };

type Preview =
  | { kind: "move"; dBeats: number; dRows: number; copy: boolean }
  | { kind: "resize"; dBeats: number; step: number }
  | { kind: "trim"; dBeats: number; step: number }
  | { kind: "gain"; clip: Id; gain: number }
  | { kind: "fade"; clip: Id; edge: FadeEdge; beats: number }
  | { kind: "marquee"; rect: Rect }
  | { kind: "loop"; region: [number, number] | null }
  | { kind: "reorder"; track: Id; to: number }
  /** `at`: the beat a sample or a file would start on (a device has none), `y` where it is held. */
  | { kind: "drop"; row: number; at?: number; y?: number }
  | { kind: "marker"; id: Id; beat: number }
  | { kind: "auto"; lane: Id; points: AutomationPoint[]; hot: number }
  | null;

/** What the mouse does on the clips, for the status bar. */
const CLIP_HINT = "Double-click: new clip · Ctrl-drag: copy · Right-click: delete (Shift: menu)";
const VIEW_KEY = "nervess.playlist.view.v1";
const RIPPLE_KEY = "nervess.playlist.ripple.v1";
function loadView(): View {
  const v: View = { pxPerBeat: 22, scrollX: 0, scrollY: 0, trackH: 54 };
  try {
    const saved = JSON.parse(globalThis.localStorage?.getItem(VIEW_KEY) ?? "null");
    if (typeof saved?.pxPerBeat === "number") v.pxPerBeat = saved.pxPerBeat;
    if (typeof saved?.trackH === "number") v.trackH = saved.trackH;
  } catch {
    /* no storage */
  }
  return v;
}

/** Opens a clip in its editor, which takes the keys: Ctrl+A then selects its notes, not every clip. */
function openClip(id: number) {
  useStudio.getState().openClip(id);
  requestAnimationFrame(() => focusArea("pianoroll"));
}

const firstIds = (created: number[][]) => created.map((o) => o[0]).filter((id): id is number => id !== undefined);

/** The arrangement: track list, ruler with loop region, clips on a canvas, playhead. */
export function Playlist() {
  useShortcutTips();
  const project = useStudio((s) => s.project);
  const selectedClips = useStudio((s) => s.selectedClips);
  const selectedTrack = useStudio((s) => s.selectedTrack);
  const snap = useStudio((s) => s.ui.snap);
  const setUi = useStudio((s) => s.setUi);
  // Canvases repaint with the new colours when the theme changes.
  const theme = useStudio((s) => s.ui.theme);
  const run = useStudio((s) => s.run);
  const select = useStudio((s) => s.select);

  const [baseView, setView] = useState<View>(loadView);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [preview, setPreviewState] = useState<Preview>(null);
  const follow = useStudio((s) => s.ui.follow);
  const toggleFollow = () => useStudio.getState().setUi({ follow: !useStudio.getState().ui.follow });
  // Ripple editing: deletes close the gap on their track, resizes push or pull what follows.
  const [ripple, setRippleState] = useState(() => {
    try {
      return globalThis.localStorage?.getItem(RIPPLE_KEY) === "1";
    } catch {
      return false;
    }
  });
  const setRipple = (on: boolean) => {
    setRippleState(on);
    try {
      globalThis.localStorage?.setItem(RIPPLE_KEY, on ? "1" : "0");
    } catch {
      /* no storage */
    }
  };
  const [hoverBeat, setHoverBeat] = useState<number | null>(null);
  const [hoverMarker, setHoverMarker] = useState<Id | null>(null);
  // The clip under the pointer in the lanes: audio clips show their fade handles.
  const [hoverClip, setHoverClip] = useState<Id | null>(null);
  // Snapshots, so cut clips (and ones changed or deleted since) paste as they were copied.
  const [clipboard, setClipboard] = useState<Clip[]>([]);
  // The tracks those were copied from, and the song: in another one their ids mean other tracks.
  const copiedFrom = useRef<{ song: number; tracks: CopiedTrack[] }>({ song: 0, tracks: [] });

  const lanesRef = useRef<HTMLCanvasElement>(null);
  const rulerRef = useRef<HTMLCanvasElement>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const playheadRef = useRef<HTMLDivElement>(null);
  const gesture = useRef<Gesture | null>(null);
  const previewRef = useRef<Preview>(null);
  const setPreview = (p: Preview) => {
    previewRef.current = p;
    setPreviewState(p);
  };
  // Clips whose take lanes are open (this browser, this session: nothing in the project).
  const [laneClips, setLaneClips] = useState<Id[]>([]);

  // Zoom and lane height persist per browser.
  useEffect(() => {
    const t = setTimeout(() => {
      try {
        globalThis.localStorage?.setItem(VIEW_KEY, JSON.stringify({ pxPerBeat: baseView.pxPerBeat, trackH: baseView.trackH }));
      } catch {
        /* ignore */
      }
    }, 400);
    return () => clearTimeout(t);
  }, [baseView.pxPerBeat, baseView.trackH]);

  const allTracks = useMemo(() => project?.tracks ?? [], [project?.tracks]);
  const collapsedGroups = useStudio((s) => s.ui.collapsedGroups);
  const recording = useStudio((s) => (s.io?.state ?? "idle") !== "idle");
  const devices = useStudio((s) => s.devices);
  const collapsed = useMemo(() => new Set(collapsedGroups), [collapsedGroups]);
  // The rows shown: groups with their tracks under them, minus those of folded groups.
  const rows = useMemo(() => trackRows(allTracks, collapsed), [allTracks, collapsed]);
  // Under each track whose automation is open: its lanes, then a row to add one.
  const automationOpen = useStudio((s) => s.ui.automationOpen);
  const openLanes = useMemo(() => new Set(automationOpen), [automationOpen]);
  const display = useMemo(() => (project ? displayRows(rows, project, openLanes) : []), [rows, project, openLanes]);
  const laneCount = useMemo(() => (project ? laneCounts(project) : new Map<Id, number>()), [project]);
  const tracks = useMemo(() => display.map((r) => r.track), [display]);
  // The tracks alone (no automation rows), as the overview shows them.
  const rowTracks = useMemo(() => rows.map((r) => r.track), [rows]);
  const silenced = useMemo(() => silencedTracks(allTracks, project?.vcas), [allTracks, project?.vcas]);
  const clips = project?.clips ?? [];
  const sig = project?.time_signature ?? [4, 4];
  const bpm = project?.tempo_bpm ?? 120;
  const tempos = project?.tempo_changes;
  const meters = project?.meter_changes;
  // Repaint when an audio clip's peaks arrive.
  const peaksVersion = useSyncExternalStore(subscribePeaks, peaksVersionNow);
  const bar = beatsPerBar(sig);
  const meterBars = useMemo(() => meterRuns(sig, meters), [sig, meters]);
  /** To the grid as drawn: after a meter change its lines are counted from there. */
  const snapAt = (beat: number, step: number, mode?: "round" | "floor" | "ceil") => snapInMeter(meterBars, beat, step, mode);
  const loop = project?.loop_region ?? null;
  const markers = useMemo(() => project?.markers ?? [], [project?.markers]);
  const shownMarkers = useMemo(
    () => (preview?.kind === "marker" ? withMarkerAt(markers, preview.id, preview.beat) : markers),
    [markers, preview],
  );
  // A track's own row (its automation rows below it share the track but hold no clips).
  const rowById = useMemo(() => new Map(display.flatMap((r, i) => (r.kind === "track" ? [[r.track.id, i] as const] : []))), [display]);
  const rowOf = useCallback((id: Id) => rowById.get(id) ?? -1, [rowById]);
  const selected = useMemo(() => new Set(selectedClips), [selectedClips]);
  // Open take lanes, by row: the row leaves room for them under itself.
  const lanesByRow = useMemo(() => {
    const open = new Set(laneClips);
    const out = new Map<number, Clip[]>();
    for (const c of clips) {
      const row = rowOf(c.track);
      if (row < 0 || !open.has(c.id) || laneTakes(c).length === 0) continue;
      out.set(row, [...(out.get(row) ?? []), c]);
    }
    return out;
  }, [laneClips, clips, rowOf]);
  const gaps = useMemo(
    () => (lanesByRow.size ? tracks.map((_, row) => lanesHeight(lanesByRow.get(row) ?? [])) : undefined),
    [lanesByRow, tracks],
  );
  const view = useMemo<View>(() => (gaps ? { ...baseView, gaps } : baseView), [baseView, gaps]);
  const viewRef = useRef(view);
  viewRef.current = view;
  const toggleLanes = (clip: Clip): LanesToggle => ({
    shown: laneClips.includes(clip.id),
    toggle: () => setLaneClips((ids) => (ids.includes(clip.id) ? ids.filter((id) => id !== clip.id) : [...ids, clip.id])),
  });
  // What was just recorded is selected, so it opens in the editor and can be moved, deleted or
  // quantised at once; with takes, their lanes open to pick from.
  const beforeTake = useRef<Map<Id, number> | null>(null);
  useEffect(() => {
    if (recording) {
      beforeTake.current ??= new Map(clips.map((c) => [c.id, c.takes?.length ?? 0]));
      return;
    }
    const before = beforeTake.current;
    if (!before) return;
    const fresh = recordedClips(before, clips);
    if (fresh.length) {
      beforeTake.current = null;
      select({ selectedClips: fresh.map((c) => c.id), selectedClip: fresh[0].id });
      const withTakes = fresh.filter((c) => (c.takes?.length ?? 0) > 1).map((c) => c.id);
      if (withTakes.length) setLaneClips((ids) => [...new Set([...ids, ...withTakes])]);
      return;
    }
    // Nothing was played: a clip added later is not the recording's.
    const t = setTimeout(() => (beforeTake.current = null), 2000);
    return () => clearTimeout(t);
  }, [recording, clips]);
  /** Sends a swipe's comp; an audio clip is cut into pieces, whose lanes then stay open. */
  const sendComp = async (clip: Clip, cmd: Command) => {
    const created = await run(cmd);
    if (clip.content.type !== "audio") return;
    const pieces = created[0] ?? [];
    if (pieces.length) setLaneClips((ids) => [...ids.filter((id) => id !== clip.id), ...pieces]);
  };
  // Clips inside each shown group, drawn small on the group's lane: one thin lane per track.
  const overview = useMemo(() => {
    const out: OverviewBar[] = [];
    display.forEach((r, row) => {
      if (r.kind !== "track" || r.track.kind !== "group") return;
      const inside = new Set(descendants(allTracks, r.track.id));
      const withClips = allTracks.filter((t) => inside.has(t.id) && clips.some((c) => c.track === t.id));
      const lanes = Math.min(8, withClips.length);
      withClips.forEach((t, i) => {
        for (const c of clips) {
          if (c.track === t.id) out.push({ row, start: c.start, length: c.length, color: t.color, lane: i % 8, lanes, muted: t.mute || silenced.has(t.id) });
        }
      });
    });
    return out;
  }, [display, allTracks, clips, silenced]);

  // Automation lanes as drawn, with a point drag applied.
  const autoDraws = useMemo<AutomationDraw[]>(() => {
    if (!project) return [];
    const out: AutomationDraw[] = [];
    display.forEach((r, row) => {
      if (r.kind !== "lane") return;
      const d = describeTarget(project, devices, r.lane.target);
      const dragged = preview?.kind === "auto" && preview.lane === r.lane.id ? preview : null;
      out.push({
        row,
        color: r.track.color,
        points: dragged ? dragged.points : r.lane.points,
        range: d.range,
        enabled: r.lane.enabled,
        hot: dragged ? dragged.hot : null,
      });
    });
    return out;
  }, [display, project, devices, preview]);
  const addRows = useMemo(() => display.flatMap((r, i) => (r.kind === "add" ? [i] : [])), [display]);

  const stepFor = (alt: boolean) => (alt ? 0 : snapStep(snap, sig, view.pxPerBeat));

  // Scroll limits
  const contentW = (songEnd(clips, loop) + TAIL_BARS * bar) * view.pxPerBeat;
  const maxX = Math.max(0, contentW - size.w);
  const maxY = Math.max(0, tracks.length * view.trackH + gapsAbove(tracks.length, view) + 48 - size.h);
  const clampView = useCallback(
    (v: View): View => ({
      ...v,
      scrollX: Math.max(0, Math.min(maxX, v.scrollX)),
      scrollY: Math.max(0, Math.min(maxY, v.scrollY)),
    }),
    [maxX, maxY],
  );
  useEffect(() => {
    setView((v) => {
      const c = clampView(v);
      return c.scrollX === v.scrollX && c.scrollY === v.scrollY ? v : c;
    });
  }, [clampView]);
  // A page loaded again stands where it was left in the song.
  const placed = useRef(false);
  useEffect(() => {
    if (placed.current) return notePlaylistScroll(baseView.scrollX, baseView.scrollY);
    if (!project || !size.w) return;
    placed.current = true;
    const at = playlistScrollIn(project);
    if (at) setView((v) => clampView({ ...v, ...at }));
  }, [project, size.w, clampView, baseView.scrollX, baseView.scrollY]);

  // Another song opens at its start, not at the bar the last one was left at.
  const song = useRef(project);
  useEffect(() => {
    if (song.current && project && anotherSong(song.current, project)) setView((v) => ({ ...v, scrollX: 0, scrollY: 0 }));
    song.current = project;
  }, [project]);

  // Size of the lanes area
  const ready = project !== null;
  useLayoutEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setSize({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, [ready]);

  // Where clips overlap, the selected one lies on top: drawn last, and the first to be clicked.
  const stacked = useMemo(() => (selected.size ? [...clips.filter((c) => !selected.has(c.id)), ...clips.filter((c) => selected.has(c.id))] : clips), [clips, selected]);

  // Clips as drawn, with the drag applied
  const drawn = useMemo<ClipDraw[]>(() => {
    const out: ClipDraw[] = [];
    // What is dragged lies on top of what it passes over.
    const held: ClipDraw[] = [];
    for (const c of stacked) {
      const row = rowOf(c.track);
      if (row < 0) continue;
      const base = { clip: c, start: c.start, length: c.length, row };
      if (!preview || !selected.has(c.id)) {
        out.push(base);
      } else if (preview.kind === "move" && (preview.dBeats !== 0 || preview.dRows !== 0)) {
        out.push({ ...base, ghost: !preview.copy });
        held.push({ ...base, start: c.start + preview.dBeats, row: row + preview.dRows });
      } else if (preview.kind === "resize") {
        held.push({ ...base, length: resizeLength(c.start, c.length, preview.dBeats, preview.step, snapAt) });
      } else if (preview.kind === "trim") {
        const start = trimStart(c.start, c.length, preview.dBeats, preview.step, snapAt);
        held.push({ ...base, start, length: c.start + c.length - start, shift: start - c.start });
      } else out.push(base);
    }
    if (preview?.kind === "gain") {
      for (const d of out) if (d.clip.id === preview.clip) d.gain = preview.gain;
    }
    if (preview?.kind === "fade") {
      for (const d of out) if (d.clip.id === preview.clip) d.fade = { edge: preview.edge, beats: preview.beats };
    }
    return [...out, ...held];
  }, [stacked, rowOf, selected, preview]);

  // Paint the lanes
  useEffect(() => {
    const c = lanesRef.current;
    if (!c || size.w === 0) return;
    const dpr = window.devicePixelRatio || 1;
    // Resizing reallocates the canvas: only when the size changes (drawLanes paints it all).
    if (c.width !== Math.round(size.w * dpr)) c.width = Math.round(size.w * dpr);
    if (c.height !== Math.round(size.h * dpr)) c.height = Math.round(size.h * dpr);
    const ctx = c.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    drawLanes(ctx, {
      width: size.w,
      height: size.h,
      view,
      sig,
      meters,
      bpm,
      tempos,
      tracks,
      clips: drawn,
      selected,
      selectedTrack,
      silenced,
      loop: preview?.kind === "loop" ? preview.region : loop,
      marquee: preview?.kind === "marquee" ? preview.rect : null,
      dropRow: preview?.kind === "reorder" ? preview.to : preview?.kind === "drop" ? preview.row : null,
      markers: shownMarkers,
      overview,
      hoverClip,
    });
    drawAutomation(ctx, size.w, size.h, view, autoDraws, addRows);
  }, [drawn, size, view, sig, meters, bpm, tempos, tracks, selected, selectedTrack, silenced, loop, preview, shownMarkers, peaksVersion, theme, overview, hoverClip, autoDraws, addRows]);

  // Paint the ruler
  useEffect(() => {
    const c = rulerRef.current;
    if (!c || size.w === 0) return;
    const dpr = window.devicePixelRatio || 1;
    if (c.width !== Math.round(size.w * dpr)) c.width = Math.round(size.w * dpr);
    if (c.height !== Math.round(RULER_H * dpr)) c.height = Math.round(RULER_H * dpr);
    const ctx = c.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    drawRuler(ctx, {
      width: size.w,
      height: RULER_H,
      view,
      sig,
      meters,
      loop: preview?.kind === "loop" ? preview.region : loop,
      hover: hoverBeat,
      markers: shownMarkers,
      activeMarker: preview?.kind === "marker" ? preview.id : hoverMarker,
      section: hoverBeat !== null ? (sectionAt(markers, hoverBeat, songEnd(clips, loop))?.region ?? null) : null,
    });
  }, [size.w, view, sig, meters, loop, preview, hoverBeat, shownMarkers, hoverMarker, markers, clips, theme]);

  // Playhead (moved every frame without a React render) and follow
  useEffect(
    () =>
      onFrame(() => {
        const el = playheadRef.current;
        if (!el) return false;
        const b = currentBeat();
        const st = useStudio.getState();
        const playing = st.transport.playing;
        const x = beatToX(b, viewRef.current);
        // Beats per ms times px per beat: the playhead glides on the compositor while playing.
        const v = playing ? (tempoAt(b, st.project?.tempo_bpm ?? 120, st.project?.tempo_changes) / 60_000) * viewRef.current.pxPerBeat : 0;
        glideX(el, x, v, size.w);
        if (follow && playing && !gesture.current && size.w > 0 && (x > size.w * 0.92 || x < 0)) {
          setView((cur) => clampView({ ...cur, scrollX: b * cur.pxPerBeat - size.w * 0.08 }));
        }
        return playing ? undefined : false;
      }, wrapRef.current),
    [follow, size.w, clampView],
  );
  // A stopped playhead moves only with the view: draw it once after a scroll or zoom.
  useEffect(wakeFrames, [view]);

  // A section just copied or inserted past the edge is scrolled to. Not clamped: the song may have
  // grown by it without the new length being here yet.
  const showBeat = (beat: number) =>
    setView((v) => {
      const x = beat * v.pxPerBeat - v.scrollX;
      return x >= 0 && x < size.w * 0.85 ? v : { ...v, scrollX: Math.max(0, beat * v.pxPerBeat - size.w * 0.25) };
    });

  // A playhead sent elsewhere (Home, End, a marker, a typed position) comes into view; one placed
  // by a drag in here is where the pointer is already.
  const sought = useStudio((s) => s.sought);
  useEffect(() => {
    if (!sought || gesture.current || size.w <= 0) return;
    const x = beatToX(sought.beats, viewRef.current);
    if (x < 0 || x > size.w - 8) showBeat(sought.beats);
  }, [sought]);

  // Wheel: scroll, Shift horizontal, Ctrl zoom at the pointer, Alt track height
  const onWheel = useCallback(
    (e: WheelEvent) => {
      e.preventDefault();
      const rect = wrapRef.current?.getBoundingClientRect();
      const ax = rect ? e.clientX - rect.left : 0;
      setView((v) => {
        if (e.ctrlKey || e.metaKey) return clampView(zoomAt(v, Math.exp(-e.deltaY * 0.0015), ax));
        if (e.altKey) {
          const trackH = Math.round(Math.min(TRACK_H.max, Math.max(TRACK_H.min, v.trackH - e.deltaY * 0.05)));
          return clampView({ ...v, trackH });
        }
        const dx = e.shiftKey ? e.deltaY || e.deltaX : e.deltaX;
        const dy = e.shiftKey ? 0 : e.deltaY;
        return clampView({ ...v, scrollX: v.scrollX + dx, scrollY: v.scrollY + dy });
      });
    },
    [clampView],
  );
  useEffect(() => {
    const el = bodyRef.current;
    if (!el) return;
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [onWheel, ready]);

  const local = (e: { clientX: number; clientY: number }, el: Element) => {
    const r = el.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const selectedList = () => clips.filter((c) => selected.has(c.id));

  // ---- Lanes gestures ----
  /** Presses in a row on an automation point. */
  const pointPresses = useRef(0);
  const lastPoint = useRef<{ x: number; y: number; at: number } | null>(null);
  /** The automation lane at a lanes-canvas y, with its geometry. */
  // Rows sit below any take lanes open above them (`rowTop` counts those gaps).
  const rowTopY = (row: number) => rowTop(row, view) + 1;
  const laneAt = (y: number) => {
    const row = yToRow(y, view);
    const r = display[row];
    if (!project || r?.kind !== "lane") return null;
    const range = describeTarget(project, devices, r.lane.target).range;
    const y0 = rowTop(row, view);
    const h = view.trackH - 1;
    return { row, lane: r.lane, range, toY: (v: number) => valueToY(v, range, y0, h), toValue: (yy: number) => yToValue(yy, range, y0, h) };
  };
  // A drag held at the edge scrolls the song on under it.
  const trackDrag = useEdgeScroll({
    drag: () => {
      const g = gesture.current;
      if (!g || g.kind === "reorder" || g.kind === "pan") return null;
      const across = g.kind !== "gain" && g.kind !== "auto-curve";
      return { key: g, x: across, y: g.kind === "move" || g.kind === "marquee" };
    },
    box: () => wrapRef.current?.getBoundingClientRect() ?? null,
    at: { x: view.scrollX, y: view.scrollY, zoom: view.pxPerBeat * view.trackH },
    scroll: (dx, dy) => setView((v) => clampView({ ...v, scrollX: v.scrollX + dx, scrollY: v.scrollY + dy })),
    shift: (dx, dy) => {
      const g = gesture.current;
      if (!g) return;
      if ("x0" in g) g.x0 -= dx;
      if ("y0" in g) g.y0 -= dy;
    },
    again: (e) => (e.currentTarget === rulerRef.current ? onRulerMove : onLanesMove)(e as React.PointerEvent<HTMLCanvasElement>),
  });
  /** Escape, or a touch taken over by the system: everything is where it was. */
  const cancelDrag = () => {
    const g = gesture.current;
    gesture.current = null;
    lastPoint.current = null; // a point taken back: a press at the same place is a new one
    setPreview(null);
    if (g?.kind === "marquee") select({ selectedClips: g.additive, selectedClip: g.additive[0] ?? null });
  };
  const onLanesDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (project && e.button === 1) {
      // The middle button takes hold of the song itself, as in the piano roll.
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      e.currentTarget.style.cursor = "grabbing";
      gesture.current = { kind: "pan", x: e.clientX, y: e.clientY, scrollX: view.scrollX, scrollY: view.scrollY };
      return;
    }
    if (!project || e.button !== 0) return;
    const { x, y } = local(e, e.currentTarget);
    e.currentTarget.setPointerCapture(e.pointerId);
    const rowKind = display[yToRow(y, view)]?.kind;
    if (rowKind === "add") return;
    const al = laneAt(y);
    if (al) {
      select({ selectedTrack: display[al.row].track.id });
      const i = hitPoint(al.lane.points, x, y, (b) => beatToX(b, view), al.toY);
      pointPresses.current = i >= 0 ? pointPresses.current + 1 : 0;
      if (i >= 0) {
        gesture.current = { kind: "auto", lane: al.lane, index: i, range: al.range, row: al.row, moved: false };
        setPreview({ kind: "auto", lane: al.lane.id, points: [...al.lane.points], hot: i });
        return;
      }
      // Ctrl-drag on a segment bends it, as in every automation lane; a Ctrl-click straightens it.
      const seg = e.ctrlKey || e.metaKey ? segmentAt(al.lane.points, xToBeat(x, view)) : -1;
      if (seg >= 0) {
        gesture.current = { kind: "auto-curve", lane: al.lane, index: seg, y0: y, moved: false };
        setPreview({ kind: "auto", lane: al.lane.id, points: [...al.lane.points], hot: seg });
        return;
      }
      if (secondPress(lastPoint, x, y)) return;
      // A click on the lane adds a point there (on the snap grid; Alt for free); it follows the hand until it is let go.
      const step = stepFor(e.altKey);
      const raw = Math.max(0, xToBeat(x, view));
      const point = tidyPoint({ beat: step > 0 ? snapAt(raw, step) : raw, value: al.toValue(y) }, al.range);
      const at = al.lane.points.filter((p) => p.beat <= point.beat).length;
      const points = [...al.lane.points.slice(0, at), point, ...al.lane.points.slice(at)];
      gesture.current = { kind: "auto", lane: { ...al.lane, points }, index: at, range: al.range, row: al.row, moved: false, added: true };
      setPreview({ kind: "auto", lane: al.lane.id, points, hot: at });
      return;
    }
    const multi = e.shiftKey || e.ctrlKey || e.metaKey;
    // A fade handle (top corners of an audio clip) drags that fade's length.
    const handle = hitFadeHandle(stacked, rowOf, x, y, view);
    if (handle) {
      const c = handle.clip;
      if (!selected.has(c.id)) select({ selectedClips: [c.id], selectedClip: c.id, selectedTrack: c.track });
      gesture.current = { kind: "fade", grabbed: c, edge: handle.edge };
      setPreview({ kind: "fade", clip: c.id, edge: handle.edge, beats: fadeOf(c, handle.edge) });
      return;
    }
    const hit = hitClip(stacked, rowOf, x, y, view);
    if (hit) {
      const c = hit.clip;
      const already = selected.has(c.id);
      if (!already) {
        const ids = multi ? [...selectedClips, c.id] : [c.id];
        select({ selectedClips: ids, selectedClip: c.id, selectedTrack: c.track });
      } else select({ selectedClip: c.id, selectedTrack: c.track });
      if (hit.zone === "start") {
        const step = stepFor(e.altKey);
        gesture.current = { kind: "trim", grabbed: c, x0: x, step };
        setPreview({ kind: "trim", dBeats: 0, step });
      } else if (hit.zone === "gain" && c.content.type === "audio") {
        gesture.current = { kind: "gain", grabbed: c, row: rowOf(c.track) };
        setPreview({ kind: "gain", clip: c.id, gain: c.content.gain_db });
      } else if (hit.zone === "end") {
        const step = stepFor(e.altKey);
        gesture.current = { kind: "resize", grabbed: c, x0: x, step };
        setPreview({ kind: "resize", dBeats: 0, step });
      } else {
        gesture.current = { kind: "move", grabbed: c, x0: x, y0: y, copy: false, moved: false, toggle: already && multi };
      }
      return;
    }
    const row = yToRow(y, view);
    if (row >= 0 && row < tracks.length) select({ selectedTrack: tracks[row].id });
    gesture.current = { kind: "marquee", x0: x, y0: y, additive: multi ? selectedClips : [] };
    if (!multi) select({ selectedClips: [], selectedClip: null });
  };

  const onLanesMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const { x, y } = local(e, e.currentTarget);
    setHoverBeat(xToBeat(x, view));
    const g = gesture.current;
    if (g?.kind === "pan") return setView((v) => clampView({ ...v, scrollX: g.scrollX - (e.clientX - g.x), scrollY: g.scrollY - (e.clientY - g.y) }));
    if (!g && laneAt(y)) {
      const al = laneAt(y)!;
      e.currentTarget.style.cursor = hitPoint(al.lane.points, x, y, (b) => beatToX(b, view), al.toY) >= 0 ? "move" : "crosshair";
      return;
    }
    if (g?.kind === "auto-curve") {
      if (!g.moved && Math.abs(y - g.y0) < 2) return;
      g.moved = true;
      const pts = g.lane.points;
      const a = pts[g.index];
      const rising = pts[g.index + 1].value >= a.value;
      const curve = dragCurve(a.curve ?? 0, y - g.y0, rising);
      setPreview({ kind: "auto", lane: g.lane.id, points: pts.map((q, j) => (j === g.index ? { ...q, curve } : q)), hot: g.index });
      e.currentTarget.style.cursor = "ns-resize";
      return;
    }
    if (g?.kind === "auto") {
      const al = laneAt(rowTopY(g.row));
      if (!al) return;
      const step = stepFor(e.altKey);
      const raw = Math.max(0, xToBeat(x, view));
      const beat = step > 0 ? snapAt(raw, step) : raw;
      // Shift keeps the point's beat: only its value changes.
      const b = e.shiftKey ? g.lane.points[g.index].beat : beat;
      g.moved = true;
      setPreview({ kind: "auto", lane: g.lane.id, points: movePoint(g.lane.points, g.index, b, al.toValue(y)), hot: g.index });
      return;
    }
    if (!g) {
      const hit = hitClip(stacked, rowOf, x, y, view);
      const cursors = { end: "ew-resize", start: "w-resize", gain: "ns-resize", body: "grab" } as const;
      const onHandle = hitFadeHandle(stacked, rowOf, x, y, view);
      e.currentTarget.style.cursor = onHandle ? "col-resize" : hit ? cursors[hit.zone] : "default";
      const over = hit?.clip.id ?? null;
      if (over !== hoverClip) setHoverClip(over);
      return;
    }
    if (g.kind === "move") {
      if (!g.moved && Math.hypot(x - g.x0, y - g.y0) < 4) return;
      if (!g.moved) {
        g.moved = true;
        g.copy = e.ctrlKey || e.metaKey;
      }
      const grabbed = { start: g.grabbed.start, row: rowOf(g.grabbed.track) };
      const sel = selectedList().map((c) => ({ start: c.start, row: rowOf(c.track) }));
      const d = moveDelta(
        grabbed,
        sel.length ? sel : [grabbed],
        (x - g.x0) / view.pxPerBeat,
        yToRow(y, view) - yToRow(g.y0, view),
        stepFor(e.altKey),
        tracks.length,
        snapAt,
      );
      setPreview({ kind: "move", ...d, dRows: rowsThatFit(d.dRows, selectedList(), rowOf, tracks), copy: g.copy });
      e.currentTarget.style.cursor = g.copy ? "copy" : "grabbing";
    } else if (g.kind === "resize") {
      g.step = stepFor(e.altKey);
      setPreview({ kind: "resize", dBeats: (x - g.x0) / view.pxPerBeat, step: g.step });
    } else if (g.kind === "trim") {
      g.step = stepFor(e.altKey);
      setPreview({ kind: "trim", dBeats: (x - g.x0) / view.pxPerBeat, step: g.step });
    } else if (g.kind === "gain") {
      setPreview({ kind: "gain", clip: g.grabbed.id, gain: yToGain(clipRect(g.grabbed, g.row, view), y) });
    } else if (g.kind === "fade") {
      setPreview({ kind: "fade", clip: g.grabbed.id, edge: g.edge, beats: fadeDrag(g.grabbed, g.edge, xToBeat(x, view)) });
    } else if (g.kind === "marquee") {
      const rect = { x: g.x0, y: g.y0, w: x - g.x0, h: y - g.y0 };
      setPreview({ kind: "marquee", rect });
      const ids = clipsInRect(clips, rowOf, rect, view);
      select({ selectedClips: [...new Set([...g.additive, ...ids])], selectedClip: ids[0] ?? null });
    }
  };

  const onLanesUp = async (e: React.PointerEvent<HTMLCanvasElement>) => {
    const g = gesture.current;
    const p = previewRef.current;
    gesture.current = null;
    setPreview(null);
    if (!g || !project) return;
    if (g.kind === "auto-curve") {
      const was = g.lane.points[g.index].curve ?? 0;
      const now = g.moved && p?.kind === "auto" ? (p.points[g.index].curve ?? 0) : 0;
      if (now !== was) void run(setCurve(g.lane, g.index, now));
      return;
    }
    if (g.kind === "auto") {
      if (g.added) {
        const point = (p?.kind === "auto" ? p.points : g.lane.points)[g.index];
        void run({ type: "add_automation_point", lane: g.lane.id, point: tidyPoint(point, g.range) });
      } else if (g.moved && p?.kind === "auto") {
        void run({ type: "set_automation_points", lane: g.lane.id, points: p.points.map((q) => tidyPoint(q, g.range)) });
      }
      return;
    }
    const sel = selectedList();
    if (g.kind === "move") {
      if (!g.moved) {
        // A plain click narrows the selection to the clip; Ctrl/Shift-click on a selected one drops it.
        if (g.toggle) {
          const ids = selectedClips.filter((id) => id !== g.grabbed.id);
          select({ selectedClips: ids, selectedClip: ids[0] ?? null });
        } else if (!(e.shiftKey || e.ctrlKey || e.metaKey)) {
          select({ selectedClips: [g.grabbed.id], selectedClip: g.grabbed.id });
        }
        return;
      }
      if (p?.kind !== "move" || (p.dBeats === 0 && p.dRows === 0)) return;
      const target = (c: Clip) => {
        const t = tracks[rowOf(c.track) + p.dRows];
        return t && t.kind !== "group" ? t.id : c.track;
      };
      if (p.copy) {
        // One command per copy, onto its target track: the whole copy-drag is one undo step.
        const ids = firstIds(
          await run(
            ...sel.map(
              (c): Command => ({ type: "duplicate_clip", clip: c.id, start: c.start + p.dBeats, track: p.dRows !== 0 ? target(c) : null }),
            ),
          ),
        );
        if (ids.length) select({ selectedClips: ids, selectedClip: ids[0], selectedTrack: target(g.grabbed) });
      } else {
        // The track the clip lands on is the one in use now.
        if (p.dRows !== 0) select({ selectedTrack: target(g.grabbed) });
        void run(
          ...sel.map(
            (c): Command => ({
              type: "move_clip",
              clip: c.id,
              start: c.start + p.dBeats,
              track: p.dRows !== 0 ? target(c) : null,
            }),
          ),
        );
      }
    } else if (g.kind === "trim" && p?.kind === "trim") {
      const cmds = sel
        .map((c) => ({ c, start: trimStart(c.start, c.length, p.dBeats, p.step, snapAt) }))
        .filter(({ c, start }) => start !== c.start)
        .map(({ c, start }): Command => ({ type: "trim_clip_start", clip: c.id, start }));
      if (cmds.length) void run(...cmds);
    } else if (g.kind === "gain" && p?.kind === "gain") {
      const was = g.grabbed.content.type === "audio" ? g.grabbed.content.gain_db : 0;
      if (p.gain !== was) void run({ type: "set_audio_clip", clip: g.grabbed.id, gain_db: p.gain });
    } else if (g.kind === "fade" && p?.kind === "fade") {
      if (p.beats !== fadeOf(g.grabbed, g.edge)) void run(fadeCommand(g.grabbed.id, g.edge, p.beats));
    } else if (g.kind === "resize" && p?.kind === "resize") {
      const sized = sel
        .map((c) => ({ c, length: resizeLength(c.start, c.length, p.dBeats, p.step, snapAt) }))
        .filter(({ c, length }) => length !== c.length);
      const cmds = ripple
        ? rippleResize(clips, new Map(sized.map(({ c, length }) => [c.id, length])))
        : sized.map(({ c, length }): Command => ({ type: "resize_clip", clip: c.id, length }));
      if (cmds.length) void run(...cmds);
    }
  };

  const onLanesDouble = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (!project) return;
    const { x, y } = local(e, e.currentTarget);
    const al = laneAt(y);
    const point = al ? hitPoint(al.lane.points, x, y, (b) => beatToX(b, view), al.toY) : -1;
    // A point of a lane: its value typed (not the one this double click has just made).
    if (al && project && point >= 0 && pointPresses.current > 1) {
      const t = describeTarget(project, devices, al.lane.target);
      const p = al.lane.points[point];
      void askPointValue({ label: t.label, ...t.range }, p.value, p.beat).then((value) => {
        if (value !== null) void run({ type: "set_automation_points", lane: al.lane.id, points: al.lane.points.map((q, j) => (j === point ? { ...q, value } : q)) });
      });
      return;
    }
    if (display[yToRow(y, view)]?.kind !== "track") return;
    const hit = hitClip(stacked, rowOf, x, y, view);
    if (hit) {
      openClip(hit.clip.id);
      return;
    }
    const t = tracks[yToRow(y, view)];
    if (!t) return;
    const why = holdsNoNotes(t);
    if (why) return void toast(why);
    newClipAt(t.id, Math.max(0, snapAt(xToBeat(x, view), bar, "floor")));
  };

  const newClipAt = (track: Id, start: number) =>
    void run({ type: "add_midi_clip", track, start, length: barLength(meterBars, start), name: null }).then((created) => {
      const id = created[0]?.[0];
      if (id !== undefined) select({ selectedClips: [id], selectedClip: id, selectedTrack: track });
    });

  /** A one-bar MIDI clip at the playhead's bar on the selected track (else the first instrument
   * track): the keyboard's way to what double-clicking a lane does. */
  const newClipAtPlayhead = () => {
    if (!project) return;
    const sel = useStudio.getState().selectedTrack;
    const t = tracks.find((t) => t.id === sel && t.kind === "instrument") ?? tracks.find((t) => t.kind === "instrument");
    if (!t) return void toast("No track here plays notes yet.", "info", { label: "Add an instrument track", run: () => void addTrack("instrument") });
    newClipAt(t.id, Math.max(0, snapAt(currentBeat(), bar, "floor")));
  };

  /** What can go where nothing is yet: on a track, or below the last one. */
  const openLaneMenu = (e: React.MouseEvent, x: number, y: number) => {
    if (!project) return;
    const row = display[yToRow(y, view)];
    if (row && row.kind !== "track") return;
    if (!row) {
      return openContextMenu(e.clientX, e.clientY, [
        { label: "Add an instrument track", run: () => void addTrack("instrument") },
        { label: "Add an audio track", run: () => void addTrack("audio") },
      ]);
    }
    const t = row.track;
    const beat = Math.max(0, xToBeat(x, view));
    const at = snapAt(beat, snapStep(snap, sig, view.pxPerBeat) || 1, "floor");
    const own = clips.filter((c) => c.track === t.id).map((c) => c.id);
    openContextMenu(
      e.clientX,
      e.clientY,
      laneMenu({
        newClip: t.kind === "instrument" ? () => newClipAt(t.id, snapAt(beat, bar, "floor")) : undefined,
        paste: clipboard.length ? () => void paste(at, t.id) : undefined,
        play: () => {
          const s = useStudio.getState();
          void s.seek(at).then(() => (s.transport.playing ? undefined : s.togglePlay()));
        },
        addMarker: () => void addMarker(at),
        selectAll: own.length ? () => select({ selectedClips: own, selectedClip: own[0], selectedTrack: t.id }) : undefined,
      }),
    );
  };

  const onLanesContext = (e: React.MouseEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    const { x, y } = local(e, e.currentTarget);
    const al = laneAt(y);
    if (al) {
      const i = hitPoint(al.lane.points, x, y, (b) => beatToX(b, view), al.toY);
      if (i >= 0) void run({ type: "set_automation_points", lane: al.lane.id, points: al.lane.points.filter((_, j) => j !== i) });
      return;
    }
    const hit = hitClip(stacked, rowOf, x, y, view);
    if (!hit) return openLaneMenu(e, x, y);
    // Right-click deletes (FL habit); on a selected clip it deletes the whole selection.
    // Shift+right-click opens the clip menu for the same clips.
    const ids = selected.has(hit.clip.id) ? selectedClips : [hit.clip.id];
    if (e.shiftKey) {
      if (!selected.has(hit.clip.id)) select({ selectedClips: ids, selectedClip: hit.clip.id, selectedTrack: hit.clip.track });
      const targets = clips.filter((c) => ids.includes(c.id));
      const deps = {
        run: (...c: Command[]) => void run(...c),
        open: openClip,
        ask: askText,
        split: () => void split(targets),
        copy: () => copySelected(targets),
        cut: () => cutSelected(targets),
        remove: (ids: Id[]) => removeClips(ids),
        findFile: targets.some((c) => c.content.type === "audio" && peaksFor(c.content.source, PEAK_LEVELS[0], PEAK_LEVELS) === "failed")
          ? () => useStudio.getState().setDialog("media")
          : undefined,
        nextId: project?.next_id,
        allClips: clips,
        selectClips: (ids: Id[]) => select({ selectedClips: ids, selectedClip: ids[0] }),
        audioTool: ((tool, args) => void runAudioTool(tool, args)) as RunAudioTool,
        bpm: tempoAt(Math.min(...targets.map((c) => c.start)), bpm, tempos),
      };
      const menu = clipMenu(hit.clip, targets, currentBeat(), barLength(meterBars, hit.clip.start), deps);
      return openContextMenu(
        e.clientX,
        e.clientY,
        takeBadge(hit.clip) ? [...takeEntries(hit.clip, toggleLanes(hit.clip)), SEPARATOR, ...menu] : menu,
      );
    }
    const remove = () => removeClips(ids);
    // A clip with takes (a loop recording) gets a menu: pick the take that plays, or delete one.
    if (takeBadge(hit.clip)) return openContextMenu(e.clientX, e.clientY, takeMenu(hit.clip, ids.length, remove, toggleLanes(hit.clip)));
    remove();
  };

  // ---- Ruler gestures: click seeks, the top strip draws / moves / resizes the loop region ----
  const onRulerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!project || e.button !== 0) return;
    const { x, y } = local(e, e.currentTarget);
    e.currentTarget.setPointerCapture(e.pointerId);
    const beat = Math.max(0, xToBeat(x, view));
    const step = stepFor(e.altKey);
    if (y >= RULER_H - MARKER_STRIP) {
      gesture.current = null;
      const m = hitMarker(markers, x, view);
      if (e.ctrlKey || e.metaKey) loopSection(m ? m.beat : beat);
      else if (m && e.shiftKey) void run({ type: "set_marker_color", marker: m.id, color: nextMarkerColor(m.color) });
      else if (m) gesture.current = { kind: "marker", marker: m, x0: x, moved: false };
      else void useStudio.getState().seek(step > 0 ? snapAt(beat, step, "floor") : beat);
      return;
    }
    if (y < LOOP_STRIP + 2) {
      gesture.current = null;
      if (loop) {
        const x0 = beatToX(loop[0], view);
        const x1 = beatToX(loop[1], view);
        if (Math.abs(x - x0) <= 5) gesture.current = { kind: "loop-edge", edge: 0, region: loop };
        else if (Math.abs(x - x1) <= 5) gesture.current = { kind: "loop-edge", edge: 1, region: loop };
        else if (x > x0 && x < x1) gesture.current = { kind: "loop-move", b0: beat, region: loop };
      }
      if (!gesture.current) gesture.current = { kind: "loop", anchor: step > 0 ? snapAt(beat, step) : beat };
      return;
    }
    const to = step > 0 ? snapAt(beat, step, "floor") : beat;
    gesture.current = { kind: "seek", to };
    void useStudio.getState().seek(to);
  };

  const onRulerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const { x, y } = local(e, e.currentTarget);
    const beat = Math.max(0, xToBeat(x, view));
    setHoverBeat(beat);
    const g = gesture.current;
    const step = stepFor(e.altKey);
    const inMarkers = y >= RULER_H - MARKER_STRIP;
    const overMarker = inMarkers ? hitMarker(markers, x, view) : null;
    if ((overMarker?.id ?? null) !== hoverMarker && !g) setHoverMarker(overMarker?.id ?? null);
    if (g?.kind === "marker") {
      if (!g.moved && Math.abs(x - g.x0) < 4) return;
      g.moved = true;
      // It keeps its place under the pointer: the distance dragged counts, not where it was grabbed.
      const at = g.marker.beat + beat - xToBeat(g.x0, view);
      const to = Math.max(0, step > 0 ? snapAt(at, step) : at);
      setPreview({ kind: "marker", id: g.marker.id, beat: to });
      e.currentTarget.style.cursor = "grabbing";
      return;
    }
    if (!g) {
      let cursor = inMarkers ? (overMarker ? "grab" : "default") : "pointer";
      if (y < LOOP_STRIP + 2 && loop) {
        const near = Math.min(Math.abs(x - beatToX(loop[0], view)), Math.abs(x - beatToX(loop[1], view)));
        cursor = near <= 5 ? "ew-resize" : beat > loop[0] && beat < loop[1] ? "grab" : "pointer";
      }
      e.currentTarget.style.cursor = cursor;
      return;
    }
    if (g.kind === "seek") {
      // The playhead goes along with the pointer, from one line of the grid to the next.
      const to = step > 0 ? snapAt(beat, step, "floor") : Math.round(beat * 100) / 100;
      if (to !== g.to) void useStudio.getState().seek((g.to = to));
    } else if (g.kind === "loop") setPreview({ kind: "loop", region: loopFrom(g.anchor, beat, step, snapAt) });
    else if (g.kind === "loop-move") {
      let d = beat - g.b0;
      if (step > 0) d = snapAt(g.region[0] + d, step) - g.region[0];
      d = Math.max(-g.region[0], d);
      setPreview({ kind: "loop", region: [g.region[0] + d, g.region[1] + d] });
    } else if (g.kind === "loop-edge") {
      setPreview({ kind: "loop", region: loopFrom(g.region[1 - g.edge], beat, step, snapAt) });
    }
  };

  const onRulerUp = () => {
    const g = gesture.current;
    const p = previewRef.current;
    gesture.current = null;
    setPreview(null);
    if (!g || g.kind === "seek") return;
    if (g.kind === "marker") {
      if (!g.moved) void useStudio.getState().seek(g.marker.beat);
      else if (p?.kind === "marker" && p.beat !== g.marker.beat) void run({ type: "move_marker", marker: g.marker.id, beat: p.beat });
      return;
    }
    if (p?.kind === "loop" && p.region && (!loop || p.region[0] !== loop[0] || p.region[1] !== loop[1])) {
      void run({ type: "set_loop_region", region: p.region });
      useStudio.getState().note("loop", { enabled: true, region: p.region });
    }
  };

  const onRulerDouble = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const { x, y } = local(e, e.currentTarget);
    if (y >= RULER_H - MARKER_STRIP) {
      const m = hitMarker(markers, x, view);
      if (m) renameMarker(m);
      else {
        const beat = Math.max(0, xToBeat(x, view));
        const step = stepFor(e.altKey);
        addMarker(step > 0 ? snapAt(beat, step, "floor") : beat);
      }
      return;
    }
    if (y < LOOP_STRIP + 2 && loop) {
      void run({ type: "set_loop_region", region: null });
      useStudio.getState().note("loop", { enabled: false, region: loop });
    }
  };

  const onRulerContext = (e: React.MouseEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    const { x, y } = local(e, e.currentTarget);
    if (y < RULER_H - MARKER_STRIP) return;
    // Right-click deletes, as on clips.
    const m = hitMarker(markers, x, view);
    if (m) void run({ type: "remove_marker", marker: m.id });
  };

  // ---- Markers ----
  const addMarker = async (beat: number) => {
    const name = (await askText("Marker name", `Marker ${markers.length + 1}`, "Add marker"))?.trim();
    if (name) void run({ type: "add_marker", beat, name, color: null });
  };
  const renameMarker = async (m: Marker) => {
    const name = (await askText("Marker name", m.name, "Rename"))?.trim();
    if (name && name !== m.name) void run({ type: "rename_marker", marker: m.id, name });
  };
  const loopSection = (beat: number) => {
    const s = sectionAt(markers, beat, songEnd(clips, loop));
    if (!s)
      return useStudio
        .getState()
        .setError(markers.some((m) => m.beat <= beat) ? "Nothing plays after this marker yet, so there is no section to loop" : "Add a marker on the ruler to make a section to loop");
    void run({ type: "set_loop_region", region: s.region });
    useStudio.getState().note("loop", { enabled: true, region: s.region, section: s.marker.name });
  };
  /** The stretch of time edits work on: the loop region, else the marker section at the playhead. */
  const timeRange = (): [number, number] | null => {
    if (loop) return loop;
    const s = sectionAt(markers, currentBeat(), songEnd(clips, loop));
    return s ? s.region : null;
  };
  const editTime = (op: "insert" | "remove" | "duplicate") => {
    const r = timeRange();
    if (op === "insert") {
      // A gap as long as the loop region at its start, else one bar at the playhead (on the bar).
      const [at, length] = r && loop ? [r[0], r[1] - r[0]] : [snapAt(currentBeat(), bar, "floor"), barLength(meterBars, currentBeat())];
      void run({ type: "insert_time", at, length });
      return;
    }
    if (!r) return useStudio.getState().setError("Set a loop region or add markers to pick the time to edit");
    void run(op === "remove" ? { type: "remove_time", start: r[0], end: r[1] } : { type: "duplicate_time", start: r[0], end: r[1] });
  };
  const jumpMarker = (dir: 1 | -1) => {
    const m = neighbourMarker(markers, currentBeat(), dir);
    if (m) void useStudio.getState().seek(m.beat);
  };

  // ---- Track reorder by dragging a header ----
  const onGrab = (trackId: Id, from: number) => (e: React.PointerEvent<HTMLDivElement>) => {
    const header = e.currentTarget;
    gesture.current = { kind: "reorder", track: trackId, from, y0: e.clientY };
    const move = (ev: PointerEvent) => {
      const g = gesture.current;
      if (g?.kind !== "reorder" || Math.abs(ev.clientY - g.y0) < 6) return;
      if (!header.hasPointerCapture(ev.pointerId)) header.setPointerCapture(ev.pointerId);
      const to = Math.max(0, Math.min(tracks.length - 1, g.from + Math.round((ev.clientY - g.y0) / viewRef.current.trackH)));
      setPreview({ kind: "reorder", track: g.track, to });
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      header.removeEventListener("pointercancel", cancel);
      const g = gesture.current;
      const p = previewRef.current;
      gesture.current = null;
      setPreview(null);
      if (g?.kind === "reorder" && p?.kind === "reorder" && p.to !== g.from) {
        const cmds = reorderCommands(allTracks, rows, display[g.from]?.trackRow ?? -1, display[p.to]?.trackRow ?? -1);
        if (cmds.length) void run(...cmds);
      }
    };
    const cancel = () => {
      cancelDrag();
      up();
    };
    header.addEventListener("pointercancel", cancel);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  // ---- Devices dropped from the browser: on a track, or below the tracks for a new one ----
  const dropRowAt = (clientY: number) => {
    const top = wrapRef.current?.getBoundingClientRect().top ?? 0;
    const row = yToRow(clientY - top, view);
    return row >= 0 && row < tracks.length ? row : tracks.length;
  };
  /** Where a sample or a file held there goes: the beat, and the row of its audio track, else a new one's. */
  const dropSpot = (e: React.DragEvent) => {
    const box = wrapRef.current?.getBoundingClientRect();
    const beat = Math.max(0, xToBeat(e.clientX - (box?.left ?? 0), view));
    const step = stepFor(e.altKey);
    const items = [...e.dataTransfer.items].filter((i) => i.kind === "file");
    const midi = items.length > 0 && items.every((i) => /midi/i.test(i.type));
    const row = dropRowAt(e.clientY);
    return {
      row: !midi && tracks[row]?.kind === "audio" ? row : tracks.length,
      at: midi ? snapAt(beat, bar, "floor") : step > 0 ? snapAt(beat, step, "floor") : beat,
      y: e.clientY - (box?.top ?? 0),
    };
  };
  const onDragOver = (e: React.DragEvent) => {
    // Files from the desktop (MIDI, WAV) or a device from the browser.
    if (!isFileDrag(e.dataTransfer) && !isDeviceDrag(e.dataTransfer) && !isSampleDrag(e.dataTransfer)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    const drop = isDeviceDrag(e.dataTransfer) ? { row: dropRowAt(e.clientY), at: undefined, y: undefined } : dropSpot(e);
    const was = previewRef.current;
    if (was?.kind !== "drop" || was.row !== drop.row || was.at !== drop.at || Math.abs((was.y ?? 0) - (drop.y ?? 0)) > 8) setPreview({ kind: "drop", ...drop });
  };
  const onDragLeave = (e: React.DragEvent) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null) && previewRef.current?.kind === "drop") setPreview(null);
  };
  const onDrop = (e: React.DragEvent) => {
    if (e.dataTransfer.files.length > 0) {
      e.preventDefault();
      setPreview(null);
      const left = wrapRef.current?.getBoundingClientRect().left ?? 0;
      const beat = Math.max(0, xToBeat(e.clientX - left, view));
      const step = stepFor(e.altKey);
      void importFiles([...e.dataTransfer.files], {
        // MIDI files land on the bar; samples on the snap grid of the lane they are dropped on.
        midiAt: snapAt(beat, bar, "floor"),
        audioAt: step > 0 ? snapAt(beat, step, "floor") : beat,
        track: tracks[dropRowAt(e.clientY)] ?? null,
      });
      return;
    }
    const sample = readSamplePayload(e.dataTransfer);
    if (sample) {
      e.preventDefault();
      setPreview(null);
      const left = wrapRef.current?.getBoundingClientRect().left ?? 0;
      const beat = Math.max(0, xToBeat(e.clientX - left, view));
      const step = stepFor(e.altKey);
      void placeSample(sample, step > 0 ? snapAt(beat, step, "floor") : beat, tracks[dropRowAt(e.clientY)] ?? null);
      return;
    }
    const payload = readDevicePayload(e.dataTransfer);
    setPreview(null);
    if (!payload) return;
    e.preventDefault();
    const t = tracks[dropRowAt(e.clientY)];
    if (t) void addDevice(payload, { track: t.id });
    else if (payload.role === "instrument") void addDevice(payload, { newTrack: true });
    else void addDevice(payload, { master: true });
  };

  // ---- Keys while the playlist has focus ----
  /**
   * Runs commands that make clips, then selects the new ones, unless the human changed the
   * selection while the reply was on its way (a click on another clip right after Ctrl+D):
   * a late reply must not take that choice back.
   */
  // What the keys copied, pasted or moved past the edge is scrolled to, once it is in the song.
  const byKey = useRef(false);
  useEffect(() => {
    if (!byKey.current || !selectedClips.length) return;
    const sel = clips.filter((c) => selected.has(c.id));
    if (sel.length < selectedClips.length) return;
    byKey.current = false;
    showBeat(Math.min(...sel.map((c) => c.start)));
  }, [clips, selectedClips]);
  const runThenSelect = async (cmds: Command[], pick: (outcomes: Id[][]) => Promise<Id[]> | Id[], runs = run) => {
    const before = useStudio.getState().selectedClips.join();
    const ids = await pick(await runs(...cmds));
    if (ids.length && useStudio.getState().selectedClips.join() === before) {
      byKey.current = true;
      select({ selectedClips: ids, selectedClip: ids[0] });
    }
  };
  /** Deletes clips: in ripple mode their tracks close up behind them. */
  const removeClips = (ids: readonly Id[]) => {
    if (!ids.length) return;
    void run(...(ripple ? rippleDelete(clips, ids) : ids.map((clip): Command => ({ type: "remove_clip", clip }))));
  };
  const removeSelected = () => removeClips(selectedClips);
  const duplicateSelected = async () => {
    const sel = selectedList();
    if (!sel.length) return;
    const start = Math.min(...sel.map((c) => c.start));
    const end = Math.max(...sel.map((c) => c.start + c.length));
    const len = barLength(meterBars, start);
    const span = snapTo(end - start, len, "ceil") || len;
    await runThenSelect(
      sel.map((c): Command => ({ type: "duplicate_clip", clip: c.id, start: c.start + span })),
      firstIds,
    );
  };
  const copySelected = (list = selectedList()) => {
    if (!list.length) return;
    setClipboard(list.map((c) => structuredClone(c)));
    const from = new Set(list.map((c) => c.track));
    copiedFrom.current = { song: songsOpened, tracks: allTracks.filter((t) => from.has(t.id)).map(({ id, name, kind, color }) => ({ id, name, kind, color })) };
    copied.clips = list.length;
  };
  const cutSelected = (list = selectedList()) => {
    if (!list.length) return;
    copySelected(list);
    removeClips(list.map((c) => c.id));
  };
  /** At the playhead (on the grid), onto the selected track when the copy came from one other track. */
  const paste = async (at = snapAt(currentBeat(), snapStep(snap, sig, view.pxPerBeat) || 1, "floor"), onto = selectedTrack) => {
    if (!clipboard.length) return;
    const runs = useStudio.getState().oneStep();
    const target = pasteTarget(clipboard, onto, allTracks);
    let snaps = clipboard;
    let here: readonly Pick<Track, "id" | "kind">[] = allTracks;
    if (target === null) {
      const { song, tracks: from } = copiedFrom.current;
      const missing = from.filter((f) => song !== songsOpened || !allTracks.some((t) => t.id === f.id));
      const to = tracksHere(clipboard, missing, allTracks);
      const fresh = missing.filter((f) => to.get(f.id) === null);
      if (fresh.length) {
        const made = await runs(...fresh.map(({ name, kind, color }): Command => ({ type: "add_track", name, kind, color, index: null })));
        fresh.forEach((f, i) => to.set(f.id, made[i]?.[0] ?? null));
        here = [...allTracks, ...fresh.map((f) => ({ id: to.get(f.id) ?? -1, kind: f.kind }))];
      }
      snaps = clipboard.map((c) => ({ ...c, track: to.get(c.track) ?? c.track }));
    }
    const plan = pastePlan(snaps, at, clips, here, target);
    if (!plan.first.length) return;
    await runThenSelect(
      plan.first,
      async (outcomes) => {
        const ids = outcomes.map((o) => o[0]);
        const fill = plan.second(ids);
        if (fill.length) await runs(...fill);
        return ids.filter((id): id is number => id !== undefined);
      },
      runs,
    );
  };
  const nudge = (dir: 1 | -1) => {
    const sel = selectedList();
    if (!sel.length) return;
    // A step of the grid where the first of them is going: after a meter change a bar is as long as there.
    const at = Math.min(...sel.map((c) => c.start));
    const step = stepInMeter(meterBars, dir < 0 ? at - 1e-6 : at, snapStep(snap, sig, view.pxPerBeat) || 0.25);
    if (dir < 0 && at - step < -1e-9) return;
    byKey.current = true;
    void run(...sel.map((c): Command => ({ type: "move_clip", clip: c.id, start: c.start + dir * step, track: null })));
  };
  const split = async (list = selectedList()) => {
    const at = snapAt(currentBeat(), snapStep(snap, sig, view.pxPerBeat), "round");
    const sel = list.filter((c) => canSplit(c, at));
    if (!sel.length) {
      useStudio.getState().setError("Put the playhead inside a selected clip to split it");
      return;
    }
    await runThenSelect(sel.map((c) => splitCommand(c, at)), firstIds);
  };
  /** Joins the selected clips, track by track; the earliest of each stays and is selected. */
  const join = async () => {
    const cmds = joinCommands(selectedList());
    if (!cmds.length) return useStudio.getState().setError("Select two or more clips on one track to join them");
    await runThenSelect(cmds, () => cmds.map((c) => c.clips[0]));
  };
  const stepTrack = (dir: 1 | -1) => {
    const shownTracks = rows.map((r) => r.track);
    if (!shownTracks.length) return;
    const i = shownTracks.findIndex((t) => t.id === selectedTrack);
    const next = shownTracks[Math.max(0, Math.min(shownTracks.length - 1, i < 0 ? 0 : i + dir))];
    select({ selectedTrack: next.id });
  };
  // A track selected from elsewhere (just added, a mixer strip, the arrow keys) comes into view.
  const pressed = usePressed();
  const revealed = useRef<Id | null>(null);
  const selectedRow = selectedTrack === null ? -1 : rowOf(selectedTrack);
  useEffect(() => {
    if (selectedRow < 0 || size.h <= 0 || revealed.current === selectedTrack) return;
    revealed.current = selectedTrack;
    if (pressed.current) return;
    setView((v) => {
      const top = rowTop(selectedRow, v) + v.scrollY;
      return top >= v.scrollY && top + v.trackH <= v.scrollY + size.h ? v : clampView({ ...v, scrollY: top - size.h / 2 });
    });
  }, [selectedTrack, selectedRow, size.h]);
  // So does one clip selected from elsewhere, as a sample just placed at a playhead that is out of sight.
  const shownClip = useRef<Id | null | undefined>(undefined);
  const lone = selected.size === 1 ? [...selected][0] : null;
  useEffect(() => {
    const clip = lone === null ? null : clips.find((c) => c.id === lone);
    if (clip === undefined || size.w <= 0 || shownClip.current === lone) return;
    const first = shownClip.current === undefined;
    shownClip.current = lone;
    // A reload brings back the clip and the place the playlist was left at.
    if (first || !clip || pressed.current) return;
    const v = viewRef.current;
    if (beatToX(clip.start + clip.length, v) < 0 || beatToX(clip.start, v) > size.w - 8) showBeat(clip.start);
  }, [lone, clips, size.w]);
  // An editor that opens or grows takes the playlist's lower edge: the selected track stays in sight if it was.
  const height = useRef(0);
  useEffect(() => {
    const was = height.current;
    height.current = size.h;
    if (selectedRow < 0 || size.h <= 0 || size.h >= was) return;
    setView((v) => {
      const top = rowTop(selectedRow, v) + v.scrollY;
      const end = top + v.trackH;
      const seen = end > v.scrollY && top < v.scrollY + was;
      return !seen || end <= v.scrollY + size.h ? v : clampView({ ...v, scrollY: Math.min(top, end - size.h) });
    });
  }, [size.h, selectedRow, clampView]);
  const toggleAutomation = (track: Id) => {
    const next = openLanes.has(track) ? automationOpen.filter((t) => t !== track) : [...automationOpen, track];
    setUi({ automationOpen: next });
  };
  const toggleCollapsed = (group: Id) => {
    const next = collapsed.has(group) ? collapsedGroups.filter((g) => g !== group) : [...collapsedGroups, group];
    setUi({ collapsedGroups: next });
  };
  /** Puts the selected track (or the tracks of the selected clips) into a new group. */
  const groupSelected = async () => {
    const fromClips = new Set(selectedList().map((c) => c.track));
    const ids = fromClips.size ? tracks.filter((t) => fromClips.has(t.id)).map((t) => t.id) : selectedTrack !== null ? [selectedTrack] : [];
    if (!ids.length) return;
    const created = await run({ type: "group_tracks", tracks: ids, name: null });
    const id = created[0]?.[0];
    if (id !== undefined) select({ selectedTrack: id });
  };
  /** On a group: dissolve it. On a track inside one: take it out. */
  const ungroupSelected = () => {
    const t = allTracks.find((x) => x.id === selectedTrack);
    if (!t) return;
    if (t.kind === "group") void run(...ungroupCommands(allTracks, t.id));
    else if (t.group != null) {
      const outer = allTracks.find((x) => x.id === t.group)?.group ?? null;
      void run({ type: "set_track_group", track: t.id, group: outer });
    }
  };
  const foldSelected = () => {
    const t = allTracks.find((x) => x.id === selectedTrack);
    if (t?.kind === "group") toggleCollapsed(t.id);
    else if (t?.group != null) {
      toggleCollapsed(t.group);
      select({ selectedTrack: t.group });
    }
  };
  const toggleTrack = (field: "mute" | "solo") => {
    const t = tracks.find((x) => x.id === selectedTrack);
    if (!t) return;
    if (field === "mute") void run({ type: "set_track_mute", track: t.id, mute: !t.mute });
    else {
      void run({ type: "set_track_solo", track: t.id, solo: !t.solo });
      if (!t.solo) useStudio.getState().note("solo_listen", { track: t.id });
    }
  };

  const zoomBy = (f: number) => setView((v) => clampView(zoomAt(v, f, size.w / 2)));
  const zoomFit = () => {
    const end = Math.max(bar * 4, songEnd(clips, loop));
    setView((v) => clampView({ ...v, pxPerBeat: Math.max(2, Math.min(400, (size.w - 20) / end)), scrollX: 0 }));
  };

  /** An edit key with no clip to act on: says so, and offers the same for the selected track. */
  const noClip = (key: EditKey) => {
    const t = tracks.find((x) => x.id === selectedTrack);
    const instead =
      !t ? undefined
      : key === "delete" ? { label: `Delete track ${t.name}…`, run: () => void removeTrack() }
      : key === "duplicate" ? { label: `Duplicate track ${t.name}`, run: () => void duplicateTrack() }
      : undefined;
    nothingPicked(key, "clip", instead);
  };

  useShortcuts(
    "playlist",
    bindKeys(PLAYLIST_KEYS, {
      "Delete clips": () => (selectedClips.length ? removeSelected() : noClip("delete")),
      "Duplicate clips after themselves": () => (selectedClips.length ? void duplicateSelected() : noClip("duplicate")),
      "Copy clips": () => (selectedClips.length ? copySelected() : noClip("copy")),
      "Cut clips": () => (selectedClips.length ? cutSelected() : noClip("cut")),
      "Paste clips at the playhead (onto the selected track)": () => (clipboard.length ? void paste() : noClip("paste")),
      "Select all clips": () => select({ selectedClips: clips.map((c) => c.id), selectedClip: clips[0]?.id ?? null }),
      "Nudge clips left": () => nudge(-1),
      "Nudge clips right": () => nudge(1),
      "Open clip in piano roll": () => {
        const id = useStudio.getState().selectedClip;
        if (id !== null) openClip(id);
      },
      "Zoom in": () => zoomBy(1.25),
      "Zoom out": () => zoomBy(0.8),
      "Zoom to fit": zoomFit,
      "Follow playhead on / off": toggleFollow,
      "Ripple editing on / off": () => setRipple(!ripple),
      "Take lanes of the selected clips: show / hide": () => setLaneClips((open) => toggleSelectedLanes(open, clips, selectedClips)),
      "Loop the selected clips (else loop on / off)": () => {
        const sel = selectedList();
        if (!sel.length) return void useStudio.getState().toggleLoop();
        const region: [number, number] = [Math.min(...sel.map((c) => c.start)), Math.max(...sel.map((c) => c.start + c.length))];
        void run({ type: "set_loop_region", region });
        useStudio.getState().note("loop", { enabled: true, region });
      },
      "New clip at the playhead (on the selected track)": newClipAtPlayhead,
      "Split selected clips at the playhead": () => void split(),
      "Join the selected clips of a track": () => void join(),
      "Rename the selected clip or track": () => void renameSelected(),
      "Previous track": () => stepTrack(-1),
      "Next track": () => stepTrack(1),
      "Group the selected track (or the selected clips' tracks)": () => void groupSelected(),
      "Ungroup: dissolve a group, or take a track out of one": ungroupSelected,
      "Fold / unfold the selected group": foldSelected,
      "Duplicate the selected track (devices, clips and mixer)": () => void duplicateTrack(),
      "Show / hide the selected track's automation": () => {
        if (selectedTrack !== null) toggleAutomation(selectedTrack);
      },
      "Mute selected track": () => toggleTrack("mute"),
      "Solo selected track": () => toggleTrack("solo"),
      "Add a marker at the playhead": () => {
        const step = snapStep(snap, sig, view.pxPerBeat);
        addMarker(step > 0 ? snapAt(currentBeat(), step, "floor") : currentBeat());
      },
      "Insert time: a gap the loop's length at its start (else a bar at the playhead)": () => editTime("insert"),
      "Remove time: the loop region (else the section at the playhead)": () => editTime("remove"),
      "Duplicate time: repeat the loop region (else the section) after itself": () => editTime("duplicate"),
      "Previous marker": () => jumpMarker(-1),
      "Next marker": () => jumpMarker(1),
      "Loop the section at the playhead": () => loopSection(currentBeat()),
    }),
  );

  const addTrack = async (kind: "instrument" | "audio") => {
    const n = tracks.filter((t) => t.kind === kind).length + 1;
    const created = await run({
      type: "add_track",
      name: kind === "audio" ? `Audio ${n}` : `Track ${tracks.length + 1}`,
      kind,
      color: null,
      index: null,
    });
    const id = created[0]?.[0];
    if (id !== undefined) select({ selectedTrack: id });
  };
  /** Copies the selected track below itself (devices, clips, mixer) and selects the copy. */
  const duplicateTrack = async () => {
    if (selectedTrack === null) return;
    const id = (await run({ type: "duplicate_track", track: selectedTrack, name: null }))[0]?.[0];
    if (id !== undefined) select({ selectedTrack: id, selectedClips: [], selectedClip: null });
  };
  const removeTrack = async () => {
    const t = tracks.find((x) => x.id === selectedTrack);
    if (!t) return;
    const { text, hint } = deleteTrackAsk(t);
    if (await askConfirm(text, "Delete", { hint, danger: true })) void run({ type: "remove_track", track: t.id });
  };

  if (!project) {
    return (
      <div className="panel">
        <div className="panel-title">Playlist</div>
        <Connecting />
      </div>
    );
  }

  return (
    <div className="panel pl" tabIndex={0}>
      <div className="panel-title pl-toolbar">
        <span>Playlist</span>
        <span className="pl-sep" />
        <label className="pl-field" title="Snap grid (hold Alt while dragging to bypass)">
          Snap
          <select value={snap} onChange={(e) => setUi({ snap: e.target.value as SnapId })}>
            {SNAP_OPTIONS.map((o) => (
              <option key={o.id} value={o.id}>
                {o.label}
              </option>
            ))}
          </select>
        </label>
        <button className="icon-btn" title={tip("Zoom out", "Zoom out", "playlist")} aria-label="Zoom out" onClick={() => zoomBy(0.8)}>
          <Icon name="minus" size={12} />
        </button>
        <button className="icon-btn" title={tip("Zoom in", "Zoom in", "playlist")} aria-label="Zoom in" onClick={() => zoomBy(1.25)}>
          <Icon name="plus" size={12} />
        </button>
        <button className="icon-btn" title={tip("Zoom to fit", "Zoom to fit", "playlist")} aria-label="Zoom to fit" onClick={zoomFit}>
          <Icon name="fit" size={12} />
        </button>
        <button className={follow ? "on" : ""} title={tip("Follow the playhead", "Follow playhead on / off", "playlist")} onClick={toggleFollow}>
          Follow
        </button>
        <button
          className={ripple ? "on" : ""}
          title={tip("Ripple editing: deleting clips closes the gap on their track; resizing pushes what follows", "Ripple editing on / off", "playlist")}
          aria-pressed={ripple}
          onClick={() => setRipple(!ripple)}
        >
          Ripple
        </button>
        <button
          title={tip("Split the selected clips at the playhead", "Split selected clips at the playhead", "playlist")}
          disabled={selectedClips.length === 0}
          onClick={() => void split()}
        >
          Split
        </button>
        <span className="pl-pos mono" title="Position under the pointer">
          {hoverBeat !== null ? formatPositionIn(meterBars, hoverBeat) : ""}
        </span>
        <span className="tabbar-fill" />
        {selectedClips.length > 0 && <span className="pl-hint">{selectedClips.length} selected</span>}
      </div>
      <div className="pl-body" ref={bodyRef} onDragOver={onDragOver} onDragLeave={onDragLeave} onDrop={onDrop}>
        <div className="pl-headers" style={{ width: HEADER_W }}>
          <div className="pl-corner" style={{ height: RULER_H + ARRANGER_H + TEMPO_H }}>
            <button title="Add an instrument track" onClick={() => void addTrack("instrument")}>
              + Track
            </button>
            <button title="Add an audio track" onClick={() => void addTrack("audio")}>
              + Audio
            </button>
            <button title={tip("Group the selected track", "Group the selected track (or the selected clips' tracks)", "playlist")} disabled={selectedTrack === null} onClick={() => void groupSelected()}>
              + Group
            </button>
            <span className="tabbar-fill" />
            <button className="icon-btn" title={tip("Duplicate the selected track", "Duplicate the selected track (devices, clips and mixer)", "playlist")} disabled={selectedTrack === null} onClick={() => void duplicateTrack()}>
              ⧉
            </button>
            <button className="icon-btn" title="Delete the selected track" disabled={selectedTrack === null} onClick={removeTrack}>
              ✕
            </button>
          </div>
          <div
            className="pl-header-list"
            // Tab onto a track below the edge makes the browser scroll this box by itself: the lanes go along.
            onScroll={(e) => {
              const el = e.currentTarget;
              const by = el.scrollTop;
              if (by === 0) return;
              // Both in one step: a second Tab must not find the box back at its start with the rows unmoved.
              flushSync(() => setView((v) => clampView({ ...v, scrollY: v.scrollY + by })));
              el.scrollTop = 0;
            }}
          >
            <div style={{ transform: `translateY(${-view.scrollY}px)` }}>
              {/* One flat list: in a list of lists a track added above would build every header below it anew,
                  and a name being typed there would be lost. */}
              {display.flatMap((r, i) => {
                const t = r.track;
                if (r.kind === "lane") {
                  return (
                    <AutomationLaneHeader key={`lane:${r.lane.id}`} track={t} lane={r.lane} depth={r.depth} height={view.trackH} beat={hoverBeat ?? currentBeat()} />
                  );
                }
                if (r.kind === "add") return <AutomationAddHeader key={`add:${t.id}`} track={t} depth={r.depth} height={view.trackH} />;
                // A track: its header, then the names of its open take lanes (above its automation rows).
                return [
                <TrackHeader
                  key={t.id}
                  track={t}
                  index={r.trackRow}
                  depth={r.depth}
                  childCount={r.children}
                  automationOpen={openLanes.has(t.id)}
                  laneCount={laneCount.get(t.id) ?? 0}
                  onToggleAutomation={() => toggleAutomation(t.id)}
                  collapsed={collapsed.has(t.id)}
                  onToggleCollapsed={() => toggleCollapsed(t.id)}
                  height={view.trackH}
                  selected={t.id === selectedTrack}
                  implicitMute={silenced.has(t.id)}
                  onGrab={onGrab(t.id, i)}
                  dropTarget={
                    (preview?.kind === "reorder" && preview.to === i && preview.track !== t.id) ||
                    (preview?.kind === "drop" && preview.row === i)
                  }
                />,
                lanesByRow.has(i) && (
                  <TakeLaneNames
                    key={`lanes-${t.id}`}
                    clips={lanesByRow.get(i)!}
                    onClose={() => {
                      const shut = new Set(lanesByRow.get(i)!.map((c) => c.id));
                      setLaneClips((ids) => ids.filter((id) => !shut.has(id)));
                    }}
                  />
                ),
                ];
              })}
              {preview?.kind === "drop" && preview.row === tracks.length && (
                <div className="pl-drop-new" style={{ height: view.trackH }}>
                  Drop: new track
                </div>
              )}
              {tracks.length === 0 && (
                <EmptyState
                  glyph="▤"
                  title="No tracks yet"
                  hint="Add one with + Track above, or drag an instrument here from the browser."
                />
              )}
            </div>
          </div>
        </div>
        <div className="pl-arrange">
          <canvas
            ref={rulerRef}
            className="pl-ruler"
            style={{ width: size.w, height: RULER_H }}
            onPointerDown={onRulerDown}
            onPointerMove={(e) => {
              trackDrag(e);
              onRulerMove(e);
            }}
            onPointerUp={onRulerUp}
            onPointerCancel={cancelDrag}
            onPointerLeave={() => {
              setHoverBeat(null);
              setHoverMarker(null);
            }}
            onDoubleClick={onRulerDouble}
            onContextMenu={onRulerContext}
            title={
              "Click or drag: move the playhead · top strip: drag a loop region, double-click: loop off · bottom strip (markers): " +
              "double-click add / rename, drag move, click jump, Ctrl-click loop the section, Shift-click colour, right-click delete"
            }
          />
          <ArrangerLane markers={shownMarkers} songEnd={songEnd(clips, null)} bar={bar} view={view} width={size.w} run={run} show={showBeat} />
          <TempoLane
            bpm={bpm}
            sig={sig}
            tempos={project?.tempo_changes}
            meters={meters}
            view={view}
            width={size.w}
            run={run}
          />
          <div
            className="pl-lanes"
            ref={wrapRef}
            data-hint={CLIP_HINT}
          >
            <canvas
              ref={lanesRef}
              style={{ width: size.w, height: size.h }}
              // The view, for tests that click at beat / track coordinates.
              data-testid="playlist-lanes"
              data-px-per-beat={view.pxPerBeat}
              data-scroll-x={view.scrollX}
              data-scroll-y={view.scrollY}
              data-track-h={view.trackH}
              onPointerDown={onLanesDown}
              onPointerMove={(e) => {
                trackDrag(e);
                onLanesMove(e);
                e.currentTarget.dataset.hint = laneAt(local(e, e.currentTarget).y) ? LANE_HINT : CLIP_HINT;
              }}
              onPointerUp={(e) => void onLanesUp(e)}
              onPointerCancel={cancelDrag}
              onPointerLeave={() => {
                setHoverBeat(null);
                setHoverClip(null);
              }}
              onDoubleClick={onLanesDouble}
              onContextMenu={onLanesContext}
            />
            {[...lanesByRow].map(([row, list]) => {
              const top = rowTop(row, view) + view.trackH;
              const h = lanesHeight(list);
              if (top > size.h || top + h < 0) return null;
              return (
                <TakeLanes
                  key={tracks[row].id}
                  clips={list}
                  top={top}
                  width={size.w}
                  view={view}
                  color={tracks[row].color}
                  stepFor={stepFor}
                  onComp={(c, cmd) => void sendComp(c, cmd)}
                />
              );
            })}
            {allTracks.length > 0 && clips.length === 0 && !recording && (
              <div className="pl-no-clips">
                <EmptyState
                  glyph="♪"
                  title="No clips yet"
                  hint={
                    allTracks.some((x) => x.kind === "instrument")
                      ? "Double-click beside an instrument to make a clip and write its notes. Or drag a sample in."
                      : "Drag a sample in from the browser, or arm a track (●) and record."
                  }
                />
              </div>
            )}
            <RecordingBlocks tracks={tracks} view={view} height={size.h} />
            {preview?.kind === "drop" && preview.at !== undefined && (
              <div
                className="pl-drop-at"
                style={{
                  left: beatToX(preview.at, view),
                  ...(preview.row < tracks.length ? { top: rowTop(preview.row, view), height: view.trackH } : { top: 0, bottom: 0 }),
                }}
              >
                <span style={{ top: preview.row < tracks.length ? 4 : Math.max(4, Math.min(size.h - 24, (preview.y ?? 0) - 26)) }}>
                  {formatPositionIn(meterBars, preview.at).replace(/:0+$/, "")} · {tracks[preview.row]?.name ?? "new track"}
                </span>
              </div>
            )}
          </div>
          <SongOverview
            width={size.w}
            beats={contentW / view.pxPerBeat}
            scrollX={view.scrollX}
            viewW={size.w}
            pxPerBeat={view.pxPerBeat}
            tracks={rowTracks}
            clips={clips}
            markers={markers}
            loop={loop}
            onScroll={(scrollX) => setView((v) => clampView({ ...v, scrollX }))}
            onFit={zoomFit}
          />
          <div className="pl-playhead" ref={playheadRef} />
        </div>
      </div>
      <AutomationLanes headerW={HEADER_W} width={size.w} pxPerBeat={view.pxPerBeat} scrollX={view.scrollX} step={stepFor} snap={snapAt} />
    </div>
  );
}
