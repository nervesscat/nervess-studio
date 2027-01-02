// The audio clip editor: the selected audio clip's waveform with its fades, clip gain and gain
// envelope, edited by dragging, plus reverse / normalize / DC removal and split. Every edit is
// one command (or one batch) on pointer-up, never one per pointer move.

import { meterRuns } from "../../lib/meter";
import { tempoAt, tempoCommand } from "../../lib/tempoHere";
import { beatsToSeconds } from "../Transport/clock";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { Clip, FadeCurve, GainPoint, WarpMarker } from "../../api/types";
import { onFrame } from "../../components";
import { missingFile, peaksFor, peaksVersion, subscribePeaks } from "../../lib/peaks";
import { snapStep } from "../../lib/time";
import { warpOf } from "../../lib/warp";
import { openContextMenu } from "../../overlays/ContextMenu";
import { useShortcuts } from "../../shortcuts";
import { AUDIO_CLIP_KEYS, bindKeys } from "../../shortcuts/keymap";
import { currentBeat, useStudio } from "../../store";
import { PEAK_LEVELS } from "../Playlist/waveform";
import { draw, editorPeakLevel, HANDLE, lineMap, readPalette, type Palette, type Scene } from "./draw";
import * as g from "./geometry";
import { clipMenu, fadeMenu } from "./menus";
import { Toolbar } from "./Toolbar";
import { DEFAULT_SENSITIVITY, transientRequest } from "./transients";
import { useTransients } from "./useTransients";
import { runAudioTool } from "../../lib/audioTools";
import { DEFAULT_LEVEL_DB, levelRequest, tidyLevel } from "./level";
import { DEFAULT_THRESHOLD_DB, stripRequest, tidyThreshold } from "./silence";
import { clipPeak, clipRms, normalizeGainFor } from "./wave";
import { bpmInName, fitLength, playsToEnd, warpedSecondsAt } from "./warp";
import { WarpBar } from "./WarpBar";
import { WarpStrip } from "./WarpStrip";
import "../PianoRoll/pianoroll.css";
import { savedViewKey } from "../PianoRoll/viewMemory";
import "./audioclip.css";

/** What a gesture shows before its command lands. */
interface Preview {
  fadeIn?: number;
  fadeOut?: number;
  gainDb?: number;
  envelope?: GainPoint[];
}

type Drag =
  | { kind: "fade"; edge: g.FadeEdge; moved: boolean }
  | { kind: "line"; x: number; y: number; startDb: number; moved: boolean }
  | { kind: "point"; index: number; x: number; y: number; moved: boolean }
  | { kind: "scroll"; x: number; scrollBeat: number };

const audioViews = new Map<string, { view: g.View; fitted: boolean }>();

/** The editor for one audio clip (the piano roll tab shows it when the selected clip is audio). */
export function AudioClipEditor({ clip }: { clip: Clip }) {
  const project = useStudio((s) => s.project)!;
  const run = useStudio((s) => s.run);
  const seek = useStudio((s) => s.seek);
  const playing = useStudio((s) => s.transport.playing);
  const position = useStudio((s) => s.transport.position_beats);
  const peaksTick = useSyncExternalStore(subscribePeaks, peaksVersion);
  const a = clip.content.type === "audio" ? clip.content : null;
  const props = { ...g.DEFAULT_PROPS, ...(a?.props ?? {}) };
  const track = project.tracks.find((t) => t.id === clip.track);
  const color = track?.color ?? "#4ea1d3";
  // The tempo where the clip stands: the song may have changed it on the way.
  const here = tempoAt(project, clip.start);
  const bpm = here.bpm || 120;
  const runs = useMemo(() => meterRuns(project.time_signature, project.meter_changes), [project.time_signature, project.meter_changes]);

  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const palette = useRef<Palette | null>(null);
  const drag = useRef<Drag | null>(null);
  const lastAdd = useRef<{ at: number; index: number } | null>(null);
  // Zoom and scroll survive the tab being hidden (the bottom area unmounts it), as in the piano roll.
  const memKey = savedViewKey(project.name, clip);
  const kept = audioViews.get(memKey);
  const fitted = useRef(kept?.fitted ?? false);
  const [view, setView] = useState<g.View>(kept?.view ?? { pxPerBeat: 32, scrollBeat: 0, width: 0, height: 0 });
  const viewNow = useRef(view);
  viewNow.current = view;
  useEffect(
    () => () => {
      audioViews.set(memKey, { view: viewNow.current, fitted: fitted.current });
    },
    [memKey],
  );
  const [preview, setPreview] = useState<Preview | null>(null);
  const [selectedPoint, setSelectedPoint] = useState(-1);
  const [hot, setHot] = useState<Scene["hot"]>(null);
  const [showHits, setShowHits] = useState(false);
  const [sensitivity, setSensitivity] = useState(DEFAULT_SENSITIVITY);
  const [thresholdDb, setThresholdDb] = useState(DEFAULT_THRESHOLD_DB);
  const [levelDb, setLevelDb] = useState(DEFAULT_LEVEL_DB);
  const hits = useTransients(clip, showHits && !!a, sensitivity, bpm);
  /** Warp markers as a drag on the strip shows them. */
  const [warpPreview, setWarpPreview] = useState<WarpMarker[] | null>(null);

  // A landed edit (or anyone else's) replaces the preview.
  useEffect(() => setPreview(null), [clip.content]);

  const offset = a?.offset_seconds ?? 0;
  const gainDb = preview?.gainDb ?? a?.gain_db ?? 0;
  const fadeIn = preview?.fadeIn ?? a?.fade_in_beats ?? 0;
  const fadeOut = preview?.fadeOut ?? a?.fade_out_beats ?? 0;
  const envelope = preview?.envelope ?? props.gain_envelope ?? [];
  // Seconds of sound up to a beat of the clip, through a tempo change inside it.
  const secondsTo = (b: number) =>
    beatsToSeconds(clip.start + b, project.tempo_bpm, project.tempo_changes) - beatsToSeconds(clip.start, project.tempo_bpm, project.tempo_changes);
  const bent = (project.tempo_changes ?? []).some((t) => t.beat > clip.start && t.beat < clip.start + clip.length);
  const clipSeconds = secondsTo(clip.length);
  const warp = a ? warpOf(a) : null;
  const markers = warp?.markers ?? [];
  // A warped clip's waveform is drawn through its warp (a marker drag's preview included).
  const wave = {
    offsetSeconds: offset,
    clipSeconds,
    reversed: props.reversed,
    reverseAnchor: props.reverse_anchor,
    secondsAt: warpedSecondsAt(clip, bpm, view.pxPerBeat, warpPreview ?? undefined) ?? (bent ? (px: number) => offset + secondsTo(px / view.pxPerBeat) : undefined),
  };
  const fades: g.Fades = { inBeats: fadeIn, outBeats: fadeOut, inCurve: props.fade_in_curve, outCurve: props.fade_out_curve };
  const map = lineMap({ view, wave, bpm, gainDb });
  const loPos = offset;
  const hiPos = offset + clipSeconds;
  const playBeat = position - clip.start;
  // While it plays, the store's position is stale: the split point is read at the click.
  const canSplit = playing || g.splitCommand(clip, position) !== null;

  // Normalize, approximated from the coarse peaks.
  const coarse = a ? peaksFor(a.source, PEAK_LEVELS[0], PEAK_LEVELS) : null;
  const normalizeMode = props.normalize_mode ?? "peak";
  const loudnessDb = props.normalize_loudness_db ?? g.DEFAULT_PROPS.normalize_loudness_db!;
  const normGain = useMemo(() => {
    const ok = coarse && coarse !== "failed";
    const span = { ...wave, secondsPerPx: 1 };
    return normalizeGainFor(props.normalize, {
      mode: normalizeMode,
      peakDb: props.normalize_peak_db,
      loudnessDb,
      peak: ok ? clipPeak(coarse, span) : 0,
      rms: ok && normalizeMode !== "peak" ? clipRms(coarse, span) : 0,
    });
  }, [props.normalize, props.normalize_peak_db, normalizeMode, loudnessDb, coarse, offset, clipSeconds, props.reversed, props.reverse_anchor]);

  // ---- Size, first fit ----
  useLayoutEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const width = el.clientWidth;
      const height = el.clientHeight;
      setView((v) => {
        if (!fitted.current && width > 0 && height > 0) {
          fitted.current = true;
          return g.fitView(clip.length, width, height);
        }
        return { ...v, width, height };
      });
    });
    ro.observe(el);
    return () => ro.disconnect();
    // Mount only: later sizes keep the user's zoom.
  }, []);

  // ---- Paint ----
  const paint = () => {
    const cv = canvas.current;
    if (!cv || !a || view.width === 0 || view.height === 0) return;
    const dpr = window.devicePixelRatio || 1;
    const w = Math.round(view.width * dpr);
    const h = Math.round(view.height * dpr);
    if (cv.width !== w || cv.height !== h) {
      cv.width = w;
      cv.height = h;
    }
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    palette.current ??= readPalette(cv);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const beat = (playing ? currentBeat() : position) - clip.start;
    draw(
      ctx,
      {
        view,
        length: clip.length,
        start: clip.start,
        runs,
        bpm,
        color,
        peaks: peaksFor(a.source, editorPeakLevel(view, bpm, 1 / dpr), PEAK_LEVELS),
        wave,
        normGain,
        gainDb,
        fades,
        envelope,
        selectedPoint,
        hot,
        playhead: beat >= 0 && beat <= clip.length ? beat : null,
        transients: showHits ? hits : null,
      },
      palette.current,
    );
  };
  const paintRef = useRef(paint);
  paintRef.current = paint;
  useLayoutEffect(() => paint());
  useEffect(() => (playing ? onFrame(() => paintRef.current()) : undefined), [playing]);
  // A theme change: read the colours again.
  const theme = useStudio((s) => s.ui.theme);
  useEffect(() => {
    palette.current = null;
    paintRef.current();
  }, [theme, peaksTick]);

  // ---- Wheel: Ctrl zooms around the pointer, otherwise scrolls ----
  const length = useRef(clip.length);
  length.current = clip.length;
  useEffect(() => {
    const cv = canvas.current;
    if (!cv) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const x = e.clientX - cv.getBoundingClientRect().left;
      if (e.ctrlKey || e.metaKey) setView((v) => g.zoomAt(v, Math.exp(-e.deltaY * 0.002), x, length.current));
      else {
        const d = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
        setView((v) => g.clampScroll({ ...v, scrollBeat: v.scrollBeat + d / v.pxPerBeat }, length.current));
      }
    };
    cv.addEventListener("wheel", onWheel, { passive: false });
    return () => cv.removeEventListener("wheel", onWheel);
  }, []);

  // ---- Edits ----
  const commit = async (p: Preview, ...cmds: Parameters<typeof run>) => {
    setPreview(p);
    const r = await run(...cmds);
    if (!r.length) setPreview(null);
  };
  /** Sets a fade's length (clamped to the room the other fade leaves). */
  const setFade = (edge: g.FadeEdge, beats: number) => {
    const v = g.dragFade(edge, edge === "in" ? beats : clip.length - beats, clip.length, edge === "in" ? fadeOut : fadeIn);
    void commit(edge === "in" ? { fadeIn: v } : { fadeOut: v }, g.fadeCommand(clip.id, edge, v));
  };
  const setGain = (db: number) => void commit({ gainDb: g.tidyDb(db) }, g.gainCommand(clip.id, db));
  const setProps = (change: g.PropsChange) => void run(g.propsCommand(clip.id, change));
  const setCurve = (edge: g.FadeEdge, c: FadeCurve) => setProps(edge === "in" ? { fade_in_curve: c } : { fade_out_curve: c });
  const setEnvelope = (points: GainPoint[]) => void commit({ envelope: points }, g.envelopeCommand(clip.id, points));
  const removeSelected = (i = selectedPoint) => {
    if (i < 0 || i >= envelope.length) return;
    setSelectedPoint(-1);
    setEnvelope(g.removePoint(envelope, i));
  };
  const split = () => {
    const cmd = g.splitCommand(clip, playing ? currentBeat() : position);
    if (cmd) void run(cmd);
  };
  const slice = () => void runAudioTool("slice_clip", transientRequest(clip.id, sensitivity));
  const toSampler = () => void runAudioTool("slice_to_sampler", transientRequest(clip.id, sensitivity));
  const stripSilence = () => void runAudioTool("strip_silence", stripRequest(clip.id, thresholdDb));
  const level = () => void runAudioTool("level_clip", levelRequest(clip.id, levelDb));
  const fit = () => setView((v) => g.fitView(clip.length, v.width, v.height));
  /** Resizes a warped clip to end where its sample ends (the sample's length from its peaks). */
  const sampleSeconds = coarse && coarse !== "failed" ? coarse.seconds : null;
  const fitLen = warp?.enabled && sampleSeconds !== null ? fitLength(clip, bpm, sampleSeconds) : null;
  // A clip that held its whole sample still does once it follows the tempo.
  const wholeSample = !warp?.enabled && sampleSeconds !== null && playsToEnd(clip, offset, bpm, sampleSeconds);
  const fitToSample = fitLen !== null ? () => void run({ type: "resize_clip", clip: clip.id, length: fitLen }) : null;
  const zoom = (f: number) => setView((v) => g.zoomAt(v, f, v.width / 2, clip.length));

  useShortcuts(
    "pianoroll",
    bindKeys(AUDIO_CLIP_KEYS, {
      "Delete envelope point": () => removeSelected(),
      "Deselect envelope point": () => setSelectedPoint(-1),
    }),
  );

  // ---- Hit-testing ----
  const local = (e: { clientX: number; clientY: number }) => {
    const r = canvas.current!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const fadeHandleAt = (x: number, y: number): g.FadeEdge | null => {
    if (y < g.RULER_H - 2 || y > g.RULER_H + HANDLE + 4) return null;
    const near = (b: number) => Math.abs(g.beatToX(b, view) - x) <= HANDLE / 2 + 3;
    // Both at one spot (no fades yet): the half of the clip decides.
    const inNear = near(fadeIn);
    const outNear = near(clip.length - fadeOut);
    if (inNear && outNear) return g.xToBeat(x, view) < clip.length / 2 ? "in" : "out";
    return inNear ? "in" : outNear ? "out" : null;
  };
  const inClip = (x: number) => x >= g.beatToX(0, view) && x <= g.beatToX(clip.length, view);
  const targetAt = (x: number, y: number): Scene["hot"] => {
    const f = fadeHandleAt(x, y);
    if (f) return f === "in" ? "fadeIn" : "fadeOut";
    if (y < g.RULER_H || !inClip(x)) return null;
    const i = g.hitPoint(envelope, x, y, map);
    if (i >= 0) return i;
    return g.onLine(envelope, x, y, map) ? "line" : null;
  };

  // ---- Pointer ----
  const onPointerDown = (e: React.PointerEvent) => {
    if (!a) return;
    const { x, y } = local(e);
    const target = targetAt(x, y);
    if (e.button === 2) {
      e.preventDefault();
      const b = g.xToBeat(x, view);
      const edge: g.FadeEdge | null =
        target === "fadeIn" || (fadeIn > 0 && b >= 0 && b < fadeIn) ? "in" : target === "fadeOut" || (fadeOut > 0 && b > clip.length - fadeOut && b <= clip.length) ? "out" : null;
      if (edge && typeof target !== "number" && target !== "line")
        return openContextMenu(
          e.clientX,
          e.clientY,
          fadeMenu(edge, edge === "in" ? props.fade_in_curve : props.fade_out_curve, (edge === "in" ? fadeIn : fadeOut) > 0, (c) => setCurve(edge, c), () => setFade(edge, 0)),
        );
      if (typeof target === "number") setSelectedPoint(target);
      return openContextMenu(
        e.clientX,
        e.clientY,
        clipMenu(
          { reversed: props.reversed, normalize: props.normalize, removeDc: props.remove_dc, points: envelope.length, onPoint: typeof target === "number", canSplit },
          {
            reverse: (reversed) => setProps({ reversed }),
            normalize: (normalize) => setProps({ normalize }),
            removeDc: (remove_dc) => setProps({ remove_dc }),
            resetGain: () => setGain(0),
            removePoint: () => typeof target === "number" && removeSelected(target),
            clearEnvelope: () => setEnvelope([]),
            split,
          },
        ),
      );
    }
    if (e.button === 1) {
      e.preventDefault();
      drag.current = { kind: "scroll", x, scrollBeat: view.scrollBeat };
    } else if (e.button !== 0) return;
    else if (target === "fadeIn" || target === "fadeOut") drag.current = { kind: "fade", edge: target === "fadeIn" ? "in" : "out", moved: false };
    else if (typeof target === "number") {
      setSelectedPoint(target);
      drag.current = { kind: "point", index: target, x, y, moved: false };
    } else if (target === "line") drag.current = { kind: "line", x, y, startDb: gainDb, moved: false };
    else if (y < g.RULER_H) {
      // The ruler: move the playhead (inside the clip).
      void seek(clip.start + Math.max(0, Math.min(clip.length, g.xToBeat(x, view))));
      return;
    } else {
      setSelectedPoint(-1);
      return;
    }
    (e.target as Element).setPointerCapture?.(e.pointerId);
  };

  const onPointerMove = (e: React.PointerEvent) => {
    const { x, y } = local(e);
    const d = drag.current;
    if (!d) {
      const t = targetAt(x, y);
      if (t !== hot) setHot(t);
      return;
    }
    if (d.kind === "scroll") {
      setView((v) => g.clampScroll({ ...v, scrollBeat: d.scrollBeat - (x - d.x) / v.pxPerBeat }, clip.length));
    } else if (d.kind === "fade") {
      d.moved = true;
      const b = g.xToBeat(x, view);
      const v = g.dragFade(d.edge, b, clip.length, d.edge === "in" ? fadeOut : fadeIn);
      setPreview((p) => ({ ...p, ...(d.edge === "in" ? { fadeIn: v } : { fadeOut: v }) }));
    } else if (d.kind === "line") {
      if (!d.moved && Math.abs(y - d.y) < 3) return;
      d.moved = true;
      // Shift: fine (a tenth of the movement).
      const dy = (y - d.y) * (e.shiftKey ? 0.1 : 1);
      const startY = g.dbToY(d.startDb + g.envelopeDb(envelope, g.contentSeconds(g.xToBeat(d.x, view), offset, bpm)), view);
      const db = g.yToDb(startY + dy, view) - g.envelopeDb(envelope, g.contentSeconds(g.xToBeat(d.x, view), offset, bpm));
      setPreview((p) => ({ ...p, gainDb: g.tidyDb(Math.max(-60, db)) }));
    } else if (d.kind === "point") {
      if (!d.moved && Math.abs(x - d.x) < 3 && Math.abs(y - d.y) < 3) return;
      d.moved = true;
      const seconds = g.contentSeconds(g.xToBeat(x, view), offset, bpm);
      const db = g.yToDb(y, view) - gainDb;
      setPreview((p) => ({ ...p, envelope: g.movePoint(envelope, d.index, { seconds, db }, loPos, hiPos) }));
    }
  };

  const onPointerUp = (e: React.PointerEvent) => {
    const d = drag.current;
    drag.current = null;
    if (!d) return;
    const { x } = local(e);
    if (d.kind === "fade" && d.moved) {
      const v = (d.edge === "in" ? preview?.fadeIn : preview?.fadeOut) ?? (d.edge === "in" ? fadeIn : fadeOut);
      void commit({ ...preview }, g.fadeCommand(clip.id, d.edge, v));
    } else if (d.kind === "line") {
      if (d.moved) void commit({ ...preview }, g.gainCommand(clip.id, preview?.gainDb ?? gainDb));
      else {
        // A click on the line: a point there, on the line (so nothing jumps).
        const seconds = g.contentSeconds(g.xToBeat(x, view), offset, bpm);
        const added = g.addPoint(envelope, { seconds, db: g.envelopeDb(envelope, seconds) });
        lastAdd.current = { at: performance.now(), index: added.index };
        setSelectedPoint(added.index);
        setEnvelope(added.points);
      }
    } else if (d.kind === "point" && d.moved && preview?.envelope) setEnvelope(preview.envelope);
  };

  const onDoubleClick = (e: React.MouseEvent) => {
    const { x, y } = local(e);
    const i = g.hitPoint(envelope, x, y, map);
    // The click that made a point must not take it away again.
    const justAdded = lastAdd.current && performance.now() - lastAdd.current.at < 500 && lastAdd.current.index === i;
    if (i >= 0 && !justAdded) removeSelected(i);
    else if (i < 0 && !inClip(x)) fit();
  };

  if (!a) return null;
  const cursor =
    hot === "fadeIn" || hot === "fadeOut" ? "ew-resize" : typeof hot === "number" ? "move" : hot === "line" ? "ns-resize" : "default";
  return (
    <div className="panel pianoroll audioclip" tabIndex={0}>
      <Toolbar
        clipName={clip.name}
        trackName={track?.name ?? ""}
        source={a.source}
        color={color}
        gainDb={gainDb}
        onGain={setGain}
        fadeIn={fadeIn}
        fadeOut={fadeOut}
        fadeInCurve={props.fade_in_curve}
        fadeOutCurve={props.fade_out_curve}
        maxFade={(edge) => Math.max(0, clip.length - (edge === "in" ? fadeOut : fadeIn))}
        onFade={setFade}
        reversed={props.reversed}
        normalize={props.normalize}
        normalizePeakDb={props.normalize_peak_db}
        normalizeMode={normalizeMode}
        normalizeLoudnessDb={loudnessDb}
        removeDc={props.remove_dc}
        onProps={setProps}
        canSplit={canSplit}
        onSplit={split}
        onFit={fit}
        onZoom={zoom}
        transients={showHits}
        onTransients={setShowHits}
        sensitivity={sensitivity}
        onSensitivity={(v) => setSensitivity(transientRequest(clip.id, v).sensitivity!)}
        hitCount={hits ? hits.length : null}
        onSlice={slice}
        onToSampler={toSampler}
        thresholdDb={thresholdDb}
        onThreshold={(v) => setThresholdDb(tidyThreshold(v))}
        onStripSilence={stripSilence}
        levelDb={levelDb}
        onLevelDb={(v) => setLevelDb(tidyLevel(v))}
        onLevel={level}
      />
      {warp && (
        <WarpBar
          warp={warp}
          bpm={bpm}
          markers={markers.length}
          points={envelope.length}
          onClearEnvelope={() => setEnvelope([])}
          onWarp={(change) => void run({ type: "set_audio_warp", clip: clip.id, ...change })}
          onPitch={(change) => void run({ type: "set_audio_pitch", clip: clip.id, ...change })}
          named={bpmInName(a.source)}
          onFit={fitToSample}
          onSongTempo={(v) => void run(tempoCommand(v, here.bpmFrom))}
          onDetect={() => void runAudioTool("warp_clip", { clip: clip.id, warp: true, detect: true, ...(wholeSample ? { fit: true } : {}) }, { select: false })}
          onQuantize={() => void runAudioTool("quantize_audio", { clip: clip.id, grid: 0.25 }, { select: false })}
          onClearMarkers={() => void run(...markers.map((m) => ({ type: "remove_warp_marker", clip: clip.id, marker: m.id })))}
        />
      )}
      {warp && (
        <WarpStrip
          clip={clip}
          markers={markers}
          enabled={warp.enabled}
          bpm={bpm}
          view={view}
          grid={snapStep("auto", here.sig, view.pxPerBeat)}
          gridFrom={here.sigFrom}
          color={color}
          onPreview={setWarpPreview}
          run={run}
        />
      )}
      <div className="pr-canvas-wrap" ref={wrap} data-hint="Gain line: drag, or click for a point · Top corners: drag to fade · Ctrl+wheel: zoom">
        <canvas
          ref={canvas}
          style={{ width: view.width, height: view.height, cursor }}
          data-testid="audioclip-wave"
          data-px-per-beat={view.pxPerBeat}
          data-scroll-beat={view.scrollBeat}
          data-points={envelope.length}
          data-play-beat={playBeat}
          data-transients={showHits && hits ? hits.length : undefined}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={() => {
            drag.current = null;
            setPreview(null);
          }}
          onPointerLeave={() => !drag.current && hot !== null && setHot(null)}
          onDoubleClick={onDoubleClick}
          onContextMenu={(e) => e.preventDefault()}
        />
        {coarse === "failed" && (
          <div className="ac-missing" role="status">
            <strong>{missingFile(a!.source)}</strong>
            <button onClick={() => useStudio.getState().setDialog("media")}>Find it…</button>
          </div>
        )}
      </div>
    </div>
  );
}
