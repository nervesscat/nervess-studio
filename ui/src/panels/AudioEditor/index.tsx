// The audio editor: an audio clip's waveform on the arrangement's beats, with its warp markers
// and its warp and pitch settings. Opens in the editor tab for an audio clip (the piano roll
// hands over). Every change is a command:
//
// - drag a marker to move its beat (snapped to the grid; Alt: free), Shift-drag to slide its
//   sample point under it instead;
// - double-click the waveform to pin the sound there with a new marker (turns warp on);
// - right-click a marker, or Delete with one selected, to remove it;
// - wheel scrolls, Ctrl+wheel zooms.

import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { Clip, Command, Id, WarpMarker, WarpMode } from "../../api/types";
import { NumberDrag, Segmented, Select, Toggle } from "../../components";
import { peaksFor, peaksVersion, subscribePeaks } from "../../lib/peaks";
import { beatsPerBar, formatPosition, SNAP_OPTIONS, snapStep, type SnapId } from "../../lib/time";
import { segmentBpms, snapClipBeat, warpOf, WARP_MODES, withMarkerBeat } from "../../lib/warp";
import { currentBeat, useStudio } from "../../store";
import { beatOf, clipTimeMap, columns, fitLength, fitView, gridBeats, hitMarker, isAudio, MARKER_H, RULER_H, scaledBpm, xOf, zoomAt, type View } from "./geometry";
import "./audioeditor.css";

const MODE_LABELS = ["Tonal", "Beats", "Repitch"];
const PEAK_LEVELS = [100, 1000] as const;

interface Drag {
  marker: WarpMarker;
  /** Shift: slide the sample point instead of the beat. */
  slip: boolean;
  x: number;
  moved: boolean;
}

export function AudioEditor({ clip }: { clip: Clip }) {
  if (!isAudio(clip)) return null;
  return <Editor key={clip.id} clip={clip} />;
}

function Editor({ clip }: { clip: Clip & { content: Extract<Clip["content"], { type: "audio" }> } }) {
  const project = useStudio((s) => s.project)!;
  const run = useStudio((s) => s.run);
  const playing = useStudio((s) => s.transport.playing);
  const warp = warpOf(clip.content);
  const markers = useMemo(() => warp.markers ?? [], [warp.markers]);
  const bpm = project.tempo_bpm;
  const ts = project.time_signature;
  const track = project.tracks.find((t) => t.id === clip.track);
  const color = track?.color ?? "#4ea1d3";

  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const drag = useRef<Drag | null>(null);
  const [view, setView] = useState<View>({ beatPx: 40, scrollBeat: 0, width: 0, height: 0 });
  const [snap, setSnap] = useState<SnapId>("beat");
  const [selected, setSelected] = useState<Id | null>(null);
  /** The markers as a drag shows them, until the studio answers. */
  const [preview, setPreview] = useState<WarpMarker[] | null>(null);
  const fitted = useRef(false);
  const peaksTick = useSyncExternalStore(subscribePeaks, peaksVersion);
  const grid = snapStep(snap, ts, view.beatPx);
  const shown = preview ?? markers;

  useEffect(() => setPreview(null), [markers]);
  useEffect(() => {
    if (selected !== null && !markers.some((m) => m.id === selected)) setSelected(null);
  }, [markers, selected]);

  useLayoutEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const { clientWidth: width, clientHeight: height } = el;
      setView((v) => {
        if (!fitted.current && width > 0) {
          fitted.current = true;
          return fitView(width, height, clip.length);
        }
        return { ...v, width, height };
      });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [clip.length]);

  // ---- Paint ----
  const [, setFrame] = useState(0);
  useEffect(() => {
    if (!playing) return;
    let id = requestAnimationFrame(function tick() {
      setFrame((f) => f + 1);
      id = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(id);
  }, [playing]);

  const playhead = currentBeat() - clip.start;
  useLayoutEffect(() => {
    const cv = canvas.current;
    if (!cv || view.width === 0) return;
    const dpr = window.devicePixelRatio || 1;
    cv.width = Math.round(view.width * dpr);
    cv.height = Math.round(view.height * dpr);
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const css = getComputedStyle(cv);
    const tok = (n: string, f: string) => css.getPropertyValue(n).trim() || f;
    const pal = {
      bg: tok("--bg", "#121417"),
      panel: tok("--panel", "#1b1e22"),
      line: tok("--line", "#2e333b"),
      line2: tok("--line-2", "#3b414b"),
      text: tok("--text", "#d8dce2"),
      muted: tok("--muted", "#8a919c"),
      accent: tok("--accent", "#e0a030"),
      marker: tok("--marker", "#c9c36a"),
    };
    const { width: w, height: h } = view;
    const top = RULER_H + MARKER_H;
    ctx.fillStyle = pal.bg;
    ctx.fillRect(0, 0, w, h);
    // The clip's span.
    const x0 = xOf(view, 0);
    const x1 = xOf(view, clip.length);
    ctx.fillStyle = pal.panel;
    ctx.fillRect(x0, top, x1 - x0, h - top);
    // Grid and ruler.
    const bar = beatsPerBar(ts);
    ctx.font = "10px var(--mono, monospace)";
    for (const b of gridBeats(view, clip.start, grid > 0 ? grid : 1)) {
      const x = Math.round(xOf(view, b)) + 0.5;
      const onBar = Math.abs(((clip.start + b) / bar) % 1) < 1e-6 || Math.abs(((clip.start + b) / bar) % 1) > 1 - 1e-6;
      ctx.strokeStyle = onBar ? pal.line2 : pal.line;
      ctx.beginPath();
      ctx.moveTo(x, onBar ? 0 : RULER_H - 5);
      ctx.lineTo(x, h);
      ctx.stroke();
    }
    for (const b of gridBeats(view, clip.start, bar)) {
      ctx.fillStyle = pal.muted;
      ctx.fillText(formatPosition(clip.start + b, ts), xOf(view, b) + 3, 12);
    }
    ctx.strokeStyle = pal.line2;
    ctx.beginPath();
    ctx.moveTo(0, RULER_H + 0.5);
    ctx.lineTo(w, RULER_H + 0.5);
    ctx.moveTo(0, top + 0.5);
    ctx.lineTo(w, top + 0.5);
    ctx.stroke();
    // Waveform through the warp (the preview's markers while dragging).
    const peaks = peaksFor(clip.content.source, view.beatPx * (bpm / 60) > 400 ? 1000 : 100, PEAK_LEVELS);
    if (peaks && peaks !== "failed") {
      const map = clipTimeMap(clip, bpm, shown);
      const gain = Math.pow(10, clip.content.gain_db / 20);
      const mid = top + (h - top) / 2;
      const amp = (h - top) / 2 - 4;
      ctx.fillStyle = color;
      ctx.globalAlpha = 0.85;
      for (const c of columns(view, map, peaks, gain, 1)) {
        ctx.fillRect(c.x, mid - c.hi * amp, 1, Math.max(1, (c.hi - c.lo) * amp));
      }
      ctx.globalAlpha = 1;
    } else {
      ctx.fillStyle = pal.muted;
      ctx.fillText(peaks === "failed" ? "The sample cannot be read." : "Loading waveform…", Math.max(8, x0 + 8), top + 16);
    }
    // Outside the clip, dimmed.
    ctx.fillStyle = "rgba(0,0,0,0.35)";
    ctx.fillRect(0, top, Math.max(0, x0), h - top);
    ctx.fillRect(x1, top, Math.max(0, w - x1), h - top);
    // Warp markers, with each segment's tempo.
    const bpms = segmentBpms(shown);
    shown.forEach((m, i) => {
      const x = Math.round(xOf(view, m.beat)) + 0.5;
      const on = m.id === selected || m.id === drag.current?.marker.id;
      ctx.strokeStyle = on ? pal.accent : pal.marker;
      ctx.globalAlpha = warp.enabled ? 1 : 0.4;
      ctx.beginPath();
      ctx.moveTo(x, RULER_H);
      ctx.lineTo(x, h);
      ctx.stroke();
      ctx.fillStyle = on ? pal.accent : pal.marker;
      ctx.beginPath();
      ctx.moveTo(x - 5, RULER_H + 1);
      ctx.lineTo(x + 5, RULER_H + 1);
      ctx.lineTo(x, RULER_H + MARKER_H - 2);
      ctx.closePath();
      ctx.fill();
      const seg = bpms[i];
      if (seg !== null) {
        ctx.fillStyle = pal.text;
        ctx.fillText(`${seg.toFixed(1)}`, x + 7, RULER_H + 11);
      }
      ctx.globalAlpha = 1;
    });
    // Playhead.
    if (playhead >= 0 && playhead <= clip.length) {
      const x = Math.round(xOf(view, playhead)) + 0.5;
      ctx.strokeStyle = pal.text;
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, h);
      ctx.stroke();
    }
  });

  // ---- Commands ----
  const warpOn: Command[] = warp.enabled ? [] : [{ type: "set_audio_warp", clip: clip.id, enabled: true }];
  const setWarp = (fields: Record<string, unknown>) => void run({ type: "set_audio_warp", clip: clip.id, ...fields });
  const setPitch = (fields: Record<string, unknown>) => void run({ type: "set_audio_pitch", clip: clip.id, ...fields });
  const remove = (id: Id) => void run({ type: "remove_warp_marker", clip: clip.id, marker: id });
  const peaksNow = peaksFor(clip.content.source, 100, PEAK_LEVELS);
  const sampleSeconds = peaksNow && peaksNow !== "failed" ? peaksNow.seconds : null;
  const fit = () => {
    const length = sampleSeconds === null ? null : fitLength(clip, bpm, sampleSeconds);
    if (length !== null) void run({ type: "resize_clip", clip: clip.id, length });
  };
  const clearMarkers = () => void run(...markers.map((m) => ({ type: "remove_warp_marker", clip: clip.id, marker: m.id })));

  // ---- Pointer ----
  const local = (e: { clientX: number; clientY: number }) => {
    const r = canvas.current!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const onPointerDown = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const { x } = local(e);
    const m = hitMarker(view, shown, x);
    setSelected(m?.id ?? null);
    if (!m) return;
    canvas.current!.setPointerCapture(e.pointerId);
    drag.current = { marker: m, slip: e.shiftKey, x, moved: false };
  };
  const dragged = (d: Drag, x: number, free: boolean): WarpMarker[] => {
    if (d.slip) {
      // Slide the sound under the marker: the sample point moves by what the pixels span.
      const map = clipTimeMap(clip, bpm, markers);
      const s = map.secondsAt(beatOf(view, x)) - map.secondsAt(beatOf(view, d.x)) + d.marker.sample_seconds;
      return markers.map((m) => (m.id === d.marker.id ? { ...m, sample_seconds: Math.max(0, s) } : m));
    }
    const raw = beatOf(view, x);
    const beat = free ? raw : snapClipBeat(raw, clip.start, grid);
    return withMarkerBeat(markers, d.marker.id, beat);
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const d = drag.current;
    const { x } = local(e);
    canvas.current!.style.cursor = d || hitMarker(view, shown, x) ? "ew-resize" : "default";
    if (!d) return;
    if (!d.moved && Math.abs(x - d.x) < 3) return;
    d.moved = true;
    setPreview(dragged(d, x, e.altKey));
  };
  const onPointerUp = (e: React.PointerEvent) => {
    const d = drag.current;
    drag.current = null;
    if (!d?.moved) return;
    const next = dragged(d, local(e).x, e.altKey).find((m) => m.id === d.marker.id);
    if (!next) return;
    setPreview(dragged(d, local(e).x, e.altKey));
    void run({
      type: "move_warp_marker",
      clip: clip.id,
      marker: d.marker.id,
      beat: next.beat,
      sample_seconds: d.slip ? next.sample_seconds : null,
    });
  };
  const onDoubleClick = (e: React.MouseEvent) => {
    const { x, y } = local(e);
    if (y < RULER_H || hitMarker(view, shown, x)) return;
    const beat = beatOf(view, x);
    const s = clipTimeMap(clip, bpm).secondsAt(beat);
    if (s < 0) return;
    void run(...warpOn, { type: "add_warp_marker", clip: clip.id, sample_seconds: s, beat });
  };
  const onContextMenu = (e: React.MouseEvent) => {
    const m = hitMarker(view, shown, local(e).x);
    if (!m) return;
    e.preventDefault();
    remove(m.id);
  };
  const onWheel = (e: React.WheelEvent) => {
    const { x } = local(e);
    if (e.ctrlKey || e.metaKey) setView((v) => zoomAt(v, x, Math.exp(-e.deltaY * 0.002)));
    else setView((v) => ({ ...v, scrollBeat: v.scrollBeat + (e.deltaX || e.deltaY) / v.beatPx }));
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    if ((e.key === "Delete" || e.key === "Backspace") && selected !== null) {
      e.preventDefault();
      remove(selected);
    }
  };

  const sel = shown.find((m) => m.id === selected);
  void peaksTick;
  return (
    <div className="panel audioeditor" tabIndex={0} onKeyDown={onKeyDown}>
      <div className="ae-toolbar">
        <span className="ae-chip" style={{ background: color }} />
        <span className="ae-clip" title={clip.content.source}>
          {clip.name}
        </span>
        <span className="ae-sep" />
        <Toggle on={warp.enabled} onChange={(on) => setWarp({ enabled: on })} label="Warp" wide title="Follow the project's tempo" />
        <Segmented
          label="Warp mode"
          value={WARP_MODES.indexOf(warp.mode)}
          options={MODE_LABELS}
          onChange={(i) => setWarp({ mode: WARP_MODES[i] as WarpMode })}
        />
        <label className="ae-field" title="The tempo the sample was played at">
          Orig
          <NumberDrag
            value={warp.original_bpm ?? bpm}
            min={20}
            max={999}
            step={0.1}
            width={52}
            onCommit={(v) => setWarp({ original_bpm: v })}
          />
        </label>
        <button type="button" className="ae-btn" onClick={() => setWarp({ original_bpm: scaledBpm(warp.original_bpm ?? bpm, 0.5) })} title="Halve the original tempo (it was detected at double time)">
          ÷2
        </button>
        <button type="button" className="ae-btn" onClick={() => setWarp({ original_bpm: scaledBpm(warp.original_bpm ?? bpm, 2) })} title="Double the original tempo (it was detected at half time)">
          ×2
        </button>
        <button type="button" className="ae-btn" disabled={!warp.enabled || sampleSeconds === null} onClick={fit} title="Resize the clip to end where its sample ends">
          Fit
        </button>
        <span className="ae-sep" />
        <label className="ae-field" title="Transpose in semitones, independent of speed">
          Pitch
          <NumberDrag value={warp.transpose} min={-48} max={48} step={1} width={40} format={(v) => `${v > 0 ? "+" : ""}${v} st`} onCommit={(v) => setPitch({ transpose: v })} />
        </label>
        <label className="ae-field" title="Fine pitch in cents">
          Fine
          <NumberDrag value={warp.cents} min={-100} max={100} step={1} width={40} format={(v) => `${v > 0 ? "+" : ""}${v} ct`} onCommit={(v) => setPitch({ cents: v })} />
        </label>
        <Toggle
          on={warp.preserve_formants}
          onChange={(on) => setPitch({ preserve_formants: on })}
          label="Formants"
          wide
          title="Keep the voice's character when transposing"
        />
        <span className="ae-sep" />
        <label className="ae-field">
          Snap
          <Select value={snap} options={SNAP_OPTIONS.map((o) => ({ value: o.id, label: o.label }))} onChange={setSnap} width={92} />
        </label>
        <span className="ae-fill" />
        <span className="ae-info">
          {sel
            ? `marker ${formatPosition(clip.start + sel.beat, ts)} · ${sel.sample_seconds.toFixed(3)} s`
            : `${markers.length} marker${markers.length === 1 ? "" : "s"}`}
        </span>
        <button type="button" className="ae-btn" disabled={markers.length === 0} onClick={clearMarkers} title="Remove every warp marker">
          Clear
        </button>
      </div>
      <div className="ae-canvas-wrap" ref={wrap}>
        <canvas
          ref={canvas}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onDoubleClick={onDoubleClick}
          onContextMenu={onContextMenu}
          onWheel={onWheel}
        />
      </div>
    </div>
  );
}
