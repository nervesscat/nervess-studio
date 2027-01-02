// Canvas painting for the playlist: lanes with grid and clips, and the ruler.

import type { AudioClipProps, Clip, Id, Marker, MeterChange, Note, SamplePeaks, TempoChange, Track, Warp } from "../../api/types";
import { beatsPerBar, snapStep, type TimeSig } from "../../lib/time";
import { gridLines, meterRuns } from "../../lib/meter";
import { beatsToSeconds, tempoAt } from "../Transport/clock";
import { beatToX, clipRect, gainY, gridStep, labelEvery, noteRange, rowTop, type Rect, type View } from "./geometry";
import { compTake, laneTakes } from "./comp";
import { flagWidth, MARKER_STRIP } from "./markers";
import { missingFile, peaksFor } from "../../lib/peaks";
import { warpBadge, warpMap } from "../../lib/warp";
import { dbToGain, PEAK_LEVELS, peakLevel, secondsPerPx } from "./waveform";
import { DEFAULT_PROPS, type FadeEdge, type Fades } from "../AudioClip/geometry";
import { isDrumKind } from "../PianoRoll/drummap";
import { clipColumns, clipPeak, clipRms, normalizeGainFor, type ClipWave } from "../AudioClip/wave";
import { crossfades, fadeCurvePoints, handleX, HANDLE_PX, overlapsByIndex, playedFades, shapeColumns, showsHandles, type Crossfade } from "./fades";

export interface Palette {
  bg: string;
  lane: string;
  laneAlt: string;
  laneSel: string;
  line: string;
  lineStrong: string;
  text: string;
  muted: string;
  accent: string;
  sel: string;
  loop: string;
  marker: string;
}

/** The widest a drum hit is drawn in a clip, in pixels. */
const HIT_W = 3;

let cached: Palette | null = null;
/** The theme `cached` was read under. */
let cachedTheme: string | undefined;
/** Theme colours from the CSS tokens (read once). */
/** Forget the colours read from the theme (after a theme change). */
export function resetPalette() {
  cached = null;
}

export function palette(): Palette {
  const theme = document.documentElement.dataset.theme;
  if (cached && cachedTheme === theme) return cached;
  cachedTheme = theme;
  const s = getComputedStyle(document.documentElement);
  const v = (name: string, fallback: string) => s.getPropertyValue(name).trim() || fallback;
  cached = {
    bg: v("--bg", "#121417"),
    lane: v("--panel", "#1b1e22"),
    laneAlt: v("--panel-2", "#23272d"),
    laneSel: v("--panel-3", "#2c3139"),
    line: v("--line", "#2e333b"),
    lineStrong: v("--line-2", "#3b414b"),
    text: v("--text-bright", "#f1f3f6"),
    muted: v("--muted", "#8a919c"),
    accent: v("--accent", "#e0a030"),
    sel: v("--accent-2", "#4ea1d3"),
    loop: v("--loop-tint", "rgba(78, 161, 211, 0.10)"),
    marker: v("--marker", "#c9c36a"),
  };
  return cached;
}

/** A clip as drawn: its own geometry, or where a drag currently puts it. */
export interface ClipDraw {
  clip: Clip;
  start: number;
  length: number;
  row: number;
  ghost?: boolean;
  /** While trimming the start: how far the start moved (notes stay put in the song). */
  shift?: number;
  /** While dragging an audio clip's gain line: the gain shown. */
  gain?: number;
  /** While dragging a fade handle: that fade's length shown. */
  fade?: { edge: FadeEdge; beats: number };
}

/** A clip inside a group, as drawn on the group's lane: one thin lane per track that has clips. */
export interface OverviewBar {
  row: number;
  start: number;
  length: number;
  color: string;
  lane: number;
  lanes: number;
  /** Its track is not heard: drawn dim, as its clips are. */
  muted?: boolean;
}

/** Where a clip's name `wide` px wide is written when the clip starts left of the view: at its edge, until the clip ends. */
export const stickyX = (r: Pick<Rect, "x" | "w">, inset: number, wide: number): number => Math.max(r.x + inset, Math.min(4, r.x + r.w - wide - inset));

export interface LanesScene {
  width: number;
  height: number;
  view: View;
  sig: TimeSig;
  /** Time signature changes after the start: bar lines follow them. */
  meters?: readonly MeterChange[];
  /** The song's tempo and its changes: audio clips' waveforms are laid out in seconds. */
  bpm: number;
  tempos?: readonly TempoChange[];
  tracks: readonly Track[];
  clips: readonly ClipDraw[];
  selected: ReadonlySet<Id>;
  selectedTrack: Id | null;
  /** Tracks not heard though not muted themselves (`silencedTracks`): their clips are dimmed too. */
  silenced?: ReadonlySet<Id>;
  loop: [number, number] | null;
  marquee: Rect | null;
  /** Row a drop would land in (drag-and-drop highlight). */
  dropRow?: number | null;
  /** Arrangement markers, drawn as faint lines through the lanes. */
  markers?: readonly Marker[];
  /** The clips inside each group, drawn small on the group's own lane. */
  overview?: readonly OverviewBar[];
  /** The clip under the pointer: audio clips show their fade handles on hover. */
  hoverClip?: Id | null;
}

export function drawLanes(ctx: CanvasRenderingContext2D, s: LanesScene) {
  const p = palette();
  const { width: w, height: h, view: v } = s;
  ctx.fillStyle = p.bg;
  ctx.fillRect(0, 0, w, h);

  // Lanes
  s.tracks.forEach((t, row) => {
    const y = rowTop(row, v);
    if (y > h || y + v.trackH < 0) return;
    ctx.fillStyle = t.id === s.selectedTrack ? p.laneSel : row % 2 ? p.laneAlt : p.lane;
    ctx.fillRect(0, y, w, v.trackH);
    if (s.dropRow === row) {
      ctx.fillStyle = "rgba(224, 160, 48, 0.12)";
      ctx.fillRect(0, y, w, v.trackH);
    }
    ctx.fillStyle = p.line;
    ctx.fillRect(0, y + v.trackH - 1, w, 1);
  });
  const lanesBottom = rowTop(s.tracks.length, v);

  // Group lanes: a tinted band, and the clips inside drawn as thin bars.
  s.tracks.forEach((t, row) => {
    if (t.kind !== "group") return;
    const y = rowTop(row, v);
    if (y > h || y + v.trackH < 0) return;
    ctx.fillStyle = t.color;
    ctx.globalAlpha = 0.06;
    ctx.fillRect(0, y, w, v.trackH - 1);
    ctx.globalAlpha = 1;
  });
  if (s.overview?.length) {
    for (const o of s.overview) {
      const y = rowTop(o.row, v);
      if (y > h || y + v.trackH < 0) continue;
      const x0 = beatToX(o.start, v);
      const x1 = beatToX(o.start + o.length, v);
      if (x1 < 0 || x0 > w) continue;
      const laneH = (v.trackH - 9) / Math.max(1, o.lanes);
      const by = y + 4 + o.lane * laneH;
      const bh = Math.max(1, laneH - 1);
      ctx.fillStyle = o.color;
      ctx.globalAlpha = o.muted ? 0.18 : 0.5;
      ctx.fillRect(x0 + 0.5, by, Math.max(1, x1 - x0 - 1), bh);
      ctx.globalAlpha = o.muted ? 0.35 : 0.95;
      ctx.fillRect(x0 + 0.5, by, Math.max(1, x1 - x0 - 1), Math.min(2, bh));
    }
    ctx.globalAlpha = 1;
  }

  // Loop region tint
  if (s.loop) {
    const x0 = beatToX(s.loop[0], v);
    const x1 = beatToX(s.loop[1], v);
    ctx.fillStyle = p.loop;
    ctx.fillRect(x0, 0, x1 - x0, h);
  }

  // Grid
  const bar = beatsPerBar(s.sig);
  // The lines are where a drag snaps to in Auto: a line nothing lands on would mislead.
  const step = snapStep("auto", s.sig, v.pxPerBeat);
  const runs = meterRuns(s.sig, s.meters);
  const lines = gridLines(runs, v.scrollX / v.pxPerBeat - step, (v.scrollX + w) / v.pxPerBeat, step, Math.round(step / bar));
  // The selected lane is as light as the beat lines: there the lines are drawn lighter still.
  const selRow = s.tracks.findIndex((t) => t.id === s.selectedTrack);
  const selTop = selRow < 0 ? 0 : rowTop(selRow, v);
  for (const { beat: b, bar: isBar } of lines) {
    const x = Math.round(beatToX(b, v));
    ctx.fillStyle = isBar ? p.lineStrong : p.line;
    ctx.globalAlpha = isBar ? 1 : 0.55;
    ctx.fillRect(x, 0, 1, Math.min(h, Math.max(0, lanesBottom)));
    if (selRow < 0) continue;
    ctx.fillStyle = isBar ? p.muted : p.lineStrong;
    ctx.globalAlpha = isBar ? 0.35 : 0.65;
    ctx.fillRect(x, selTop, 1, v.trackH - 1);
  }
  ctx.globalAlpha = 1;

  // Marker lines
  for (const m of s.markers ?? []) {
    const x = Math.round(beatToX(m.beat, v));
    if (x < -1 || x > w) continue;
    ctx.fillStyle = m.color || p.marker;
    ctx.globalAlpha = 0.45;
    ctx.fillRect(x, 0, 1, Math.min(h, Math.max(0, lanesBottom)));
  }
  ctx.globalAlpha = 1;

  // Clips
  ctx.font = "600 10px Inter, system-ui, sans-serif";
  ctx.textBaseline = "top";
  // Where audio clips overlap on a lane the engine crossfades them: their fades grow to match.
  const xfades = crossfades(s.clips);
  const overlaps = overlapsByIndex(xfades);
  s.clips.forEach((d, i) => {
    const t = s.tracks[d.row];
    if (!t) return;
    const r = clipRect({ start: d.start, length: d.length }, d.row, v);
    if (r.x > w || r.x + r.w < 0 || r.y > h || r.y + r.h < 0) return;
    const a = d.clip.content.type === "audio" ? d.clip.content : null;
    const fades = a ? playedFades(a, overlaps.get(i), d.fade) : null;
    const sel = s.selected.has(d.clip.id);
    drawClip(ctx, d, r, t, sel, p, s, fades);
    if (a && !d.ghost) {
      drawGainLine(ctx, r, d.gain ?? a.gain_db, d.gain !== undefined, p);
      if (showsHandles(r) && (sel || d.clip.id === s.hoverClip || d.fade)) drawFadeHandles(ctx, r, d, v.pxPerBeat, p);
    }
  });
  for (const x of xfades) drawCrossfade(ctx, x, s, p);

  // Marquee
  if (s.marquee) {
    const m = s.marquee;
    ctx.fillStyle = "rgba(78, 161, 211, 0.15)";
    ctx.fillRect(m.x, m.y, m.w, m.h);
    ctx.strokeStyle = p.sel;
    ctx.lineWidth = 1;
    ctx.strokeRect(Math.min(m.x, m.x + m.w) + 0.5, Math.min(m.y, m.y + m.h) + 0.5, Math.abs(m.w), Math.abs(m.h));
  }
}

/** An audio clip's gain as a thin line across its body (dragged: brighter, with the dB). */
function drawGainLine(ctx: CanvasRenderingContext2D, r: Rect, gainDb: number, active: boolean, p: Palette) {
  if (r.h < 30 || r.w < 8) return;
  const y = Math.round(gainY(r, gainDb)) + 0.5;
  ctx.save();
  ctx.strokeStyle = active ? p.text : "rgba(255,255,255,.45)";
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(r.x + 2, y);
  ctx.lineTo(r.x + r.w - 2, y);
  ctx.stroke();
  if (active || gainDb !== 0) {
    const label = `${gainDb > 0 ? "+" : ""}${gainDb.toFixed(1)} dB`;
    ctx.font = "600 9px Inter, system-ui, sans-serif";
    ctx.textBaseline = "bottom";
    ctx.fillStyle = active ? p.text : "rgba(255,255,255,.7)";
    if (r.w > 50) ctx.fillText(label, r.x + r.w - ctx.measureText(label).width - 4, y - 1);
  }
  ctx.restore();
}

function drawClip(
  ctx: CanvasRenderingContext2D,
  d: ClipDraw,
  r: Rect,
  t: Track,
  selected: boolean,
  p: Palette,
  s: LanesScene,
  fades: Fades | null,
) {
  const color = t.color || p.accent;
  const muted = t.mute || !!s.silenced?.has(t.id);
  ctx.save();
  ctx.globalAlpha = d.ghost ? 0.5 : muted ? 0.45 : 1;
  // Body
  ctx.fillStyle = shade(color, -0.55);
  roundRect(ctx, r.x, r.y, r.w, r.h, 2);
  ctx.fill();
  // Title strip
  const head = Math.min(14, r.h / 3);
  ctx.fillStyle = shade(color, selected ? 0.1 : -0.15);
  roundRect(ctx, r.x, r.y, r.w, head, 2);
  ctx.fill();
  ctx.beginPath();
  ctx.rect(r.x, r.y, r.w, r.h);
  ctx.clip();
  if (r.w > 18 && head >= 9) {
    const dark = darkInkOn(color);
    ctx.fillStyle = dark ? "#101216" : selected ? "#fff" : "rgba(255,255,255,.88)";
    // A linked clip (one pattern shared by its copies) wears a link mark before its name.
    const name = d.clip.name || (d.clip.content.type === "audio" ? "Audio" : "Pattern");
    const label = d.clip.link !== undefined ? `∞ ${name}` : name;
    // An audio clip's first corner is its fade handle's.
    const inset = d.clip.content.type === "audio" && showsHandles(r) ? HANDLE_PX + 3 : 4;
    // Scrolled past the clip's start, the name stays at the edge of the view as long as there is clip for it.
    const at = r.x + inset >= 4 ? r.x + inset : stickyX(r, inset, ctx.measureText(label).width);
    ctx.fillText(label, at, r.y + 2);
    // A warped or transposed audio clip says so at the strip's right end, room permitting.
    const badge = d.clip.content.type === "audio" ? warpBadge(d.clip.content.warp) : "";
    if (badge) {
      const bw = ctx.measureText(badge).width;
      if (r.x + r.w - at > ctx.measureText(label).width + bw + inset + 8) {
        ctx.fillStyle = dark ? "rgba(16,18,22,.75)" : "rgba(255,255,255,.6)";
        ctx.fillText(badge, r.x + r.w - bw - inset, r.y + 2);
      }
    }
  }
  // Content preview
  const top = r.y + head + 2;
  const ch = r.h - head - 4;
  if (ch > 4) {
    if (d.clip.content.type === "midi") {
      const notes = d.clip.content.notes;
      const [lo, hi] = rangeOf(notes);
      const ppb = r.w / d.length;
      const span = hi - lo + 1;
      const nh = Math.max(1, Math.min(4, ch / span));
      // A drum hit has no length that matters: a mark where it falls, as the piano roll draws it.
      const hit = isDrumKind(t.instrument?.kind) ? Math.max(1, Math.min(HIT_W, ppb / 8)) : Infinity;
      // Only the part of the clip on screen is painted (the rest is clipped away anyway).
      const left = Math.max(r.x, 0);
      const right = Math.min(r.x + r.w, ctx.canvas.width);
      ctx.fillStyle = shade(color, 0.45);
      // Zoomed out, many notes land on the same pixel: a note at most one pixel wide is painted
      // only if its cell (whole pixel column, pitch row) is still empty.
      const cols = Math.max(0, Math.ceil(right - left) + 1);
      const rows = Math.ceil(span);
      const cells = notes.length > cols && cols * rows <= MAX_CELLS ? cellsFor(cols * rows) : null;
      for (const n of notes) {
        const ns = n.start - (d.shift ?? 0);
        if (ns >= d.length || ns < 0) continue;
        const nx = r.x + ns * ppb;
        if (nx > right) continue;
        const nw = Math.min(hit, Math.max(1, Math.min(n.length, d.length - ns) * ppb - 0.5));
        if (nx + nw < left) continue;
        if (cells && nw <= 1) {
          const col = Math.max(0, Math.floor(nx - left));
          const row = Math.floor(n.pitch - lo);
          if (col < cols && row >= 0 && row < rows) {
            const cell = col * rows + row;
            if (cells[cell]) continue;
            cells[cell] = 1;
          }
        }
        const ny = top + (1 - (n.pitch - lo + 0.5) / span) * ch - nh / 2;
        ctx.fillRect(nx, ny, nw, nh);
      }
    } else {
      // A trim or gain drag in progress shows the sound where it will be.
      const a = d.clip.content;
      const offset = Math.max(0, a.offset_seconds + ((d.shift ?? 0) * 60) / tempoAt(d.start, s.bpm || 120, s.tempos));
      const f = fades ?? playedFades(a);
      drawWaveform(ctx, { ...a, offset_seconds: offset, gain_db: d.gain ?? a.gain_db }, d.start, d.length, f, r, top, ch, color, s);
      if (!d.ghost) drawFades(ctx, { x: r.x, y: top, w: r.w, h: ch }, f, d.length, s.view.pxPerBeat);
    }
  }
  ctx.restore();
  // Takes badge (a loop recording's passes): "2/3", right of the title strip
  const label = takeBadge(d.clip);
  if (label && r.w > 40 && head >= 9) {
    ctx.save();
    ctx.font = "600 9px 'JetBrains Mono', ui-monospace, monospace";
    const bw = ctx.measureText(label).width + 6;
    const bx = r.x + r.w - bw - 2;
    ctx.fillStyle = "rgba(0,0,0,.55)";
    roundRect(ctx, bx, r.y + 1.5, bw, head - 3, 2);
    ctx.fill();
    ctx.fillStyle = "#fff";
    ctx.textBaseline = "middle";
    ctx.fillText(label, bx + 3, r.y + head / 2 + 0.5);
    ctx.restore();
  }
  // Outline
  ctx.strokeStyle = selected ? "#fff" : shade(color, -0.25);
  ctx.lineWidth = 1;
  roundRect(ctx, r.x + 0.5, r.y + 0.5, r.w - 1, r.h - 1, 2);
  ctx.stroke();
}

/**
 * An audio clip's waveform as it plays: from its sample's peaks, anchored at the clip's start and
 * played from `offset_seconds` (backwards when reversed), scaled by the clip's gain, normalize,
 * gain envelope and fades. Only the visible columns are drawn, one per device pixel. A centre
 * line stands in while the peaks load.
 */
function drawWaveform(
  ctx: CanvasRenderingContext2D,
  audio: { source: string; offset_seconds: number; gain_db: number; props?: AudioClipProps; warp?: Warp },
  start: number,
  length: number,
  fades: Fades,
  r: Rect,
  top: number,
  ch: number,
  color: string,
  s: LanesScene,
) {
  const mid = top + ch / 2;
  const half = ch / 2;
  const dpr = Math.max(1, ctx.getTransform().a);
  const step = 1 / dpr;
  // The tempo where the clip stands; one that changes inside it bends the time under its pixels.
  const bpm = tempoAt(start, s.bpm || 120, s.tempos);
  const seconds = (beat: number) => beatsToSeconds(start + beat, s.bpm || 120, s.tempos) - beatsToSeconds(start, s.bpm || 120, s.tempos);
  const bent = (s.tempos ?? []).some((t) => t.beat > start && t.beat < start + length);
  const spp = secondsPerPx(s.view.pxPerBeat, bpm);
  const peaks = peaksFor(audio.source, peakLevel(spp * step), PEAK_LEVELS);
  // Columns on device pixels: the clip's edge rounded to one (less than a pixel of time).
  const x0 = Math.round(r.x * dpr) / dpr;
  ctx.save();
  ctx.fillStyle = shade(color, 0.05);
  ctx.globalAlpha *= 0.6;
  ctx.fillRect(r.x, Math.round(mid * dpr) / dpr, r.w, step);
  ctx.restore();
  if (peaks === "failed") {
    ctx.fillStyle = "rgba(255,255,255,.95)";
    if (r.w > 60 && ch >= 12) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(r.x, top, r.w - 2, ch);
      ctx.clip();
      ctx.fillText(`⚠ ${missingFile(audio.source)}`, r.x + 4, top + 3);
      ctx.restore();
    }
    return;
  }
  if (!peaks) return;
  const props = audio.props ?? DEFAULT_PROPS;
  const warp = audio.warp?.enabled && !props.reversed ? warpMap(audio.warp, audio.offset_seconds, bpm) : null;
  const wave: ClipWave = {
    secondsPerPx: spp,
    offsetSeconds: audio.offset_seconds,
    clipSeconds: seconds(length),
    reversed: props.reversed,
    reverseAnchor: props.reverse_anchor,
    // A warped clip's sample is drawn through its warp, as it plays.
    secondsAt: warp ? (px) => warp.secondsAt(px / s.view.pxPerBeat) : bent ? (px) => audio.offset_seconds + seconds(px / s.view.pxPerBeat) : undefined,
  };
  const mode = props.normalize_mode ?? "peak";
  const norm = props.normalize
    ? normalizeGainFor(true, {
        mode,
        peakDb: props.normalize_peak_db,
        loudnessDb: props.normalize_loudness_db ?? DEFAULT_PROPS.normalize_loudness_db!,
        ...cachedLevels(peaks, wave, mode !== "peak"),
      })
    : 1;
  const raw = clipColumns(peaks, wave, Math.max(0, -x0), Math.min(r.w, s.width - x0), step);
  const cols = shapeColumns(
    raw,
    {
      gain: dbToGain(audio.gain_db) * norm,
      fades,
      length,
      pxPerBeat: s.view.pxPerBeat,
      offsetSeconds: audio.offset_seconds,
      secondsPerPx: spp,
      envelope: props.gain_envelope,
    },
    step,
  );
  ctx.fillStyle = shade(color, 0.4);
  ctx.beginPath();
  for (const c of cols) {
    const y0 = mid - c.hi * half;
    const y1 = mid - c.lo * half;
    ctx.rect(x0 + c.x, y0, step, Math.max(step, y1 - y0));
  }
  ctx.fill();
}

/** "2/3" for a clip playing its second of three takes, "Comp" while it plays their comp; null with fewer than two. */
export function takeBadge(clip: Pick<Clip, "takes" | "active_take">): string | null {
  const takes = clip.takes ?? [];
  if (takes.length < 2) return null;
  const comp = compTake(clip);
  if (comp && comp.id === clip.active_take) return "Comp";
  const lanes = laneTakes(clip);
  const at = lanes.findIndex((t) => t.id === clip.active_take);
  return `${at < 0 ? "?" : at + 1}/${lanes.length}`;
}

/**
 * `clipPeak` (and `clipRms` when `rms` is asked for) per peaks and file span: normalize needs
 * them every frame, the span rarely changes.
 */
const levelCache = new WeakMap<SamplePeaks, Map<string, { peak: number; rms: number }>>();
function cachedLevels(peaks: SamplePeaks, w: ClipWave, rms: boolean): { peak: number; rms: number } {
  let m = levelCache.get(peaks);
  if (!m) levelCache.set(peaks, (m = new Map()));
  const k = `${w.offsetSeconds}|${w.clipSeconds}|${w.reversed}|${w.reverseAnchor}|${rms}`;
  let v = m.get(k);
  if (v === undefined) {
    if (m.size > 256) m.clear();
    v = { peak: clipPeak(peaks, w), rms: rms ? clipRms(peaks, w) : 0 };
    m.set(k, v);
  }
  return v;
}

/** A clip's fades over its body: the faded part shaded, the curve drawn on top. */
function drawFades(ctx: CanvasRenderingContext2D, body: Rect, f: Fades, length: number, pxPerBeat: number) {
  if (body.h < 4) return;
  for (const edge of ["in", "out"] as const) {
    const pts = fadeCurvePoints(body, edge, f, length, pxPerBeat);
    if (pts.length < 2) continue;
    // The shaded part is above the curve: from the curve back along the top of the body.
    ctx.beginPath();
    ctx.moveTo(pts[0][0], pts[0][1]);
    for (const [x, y] of pts) ctx.lineTo(x, y);
    const last = pts[pts.length - 1];
    if (edge === "in") ctx.lineTo(pts[0][0], body.y);
    else ctx.lineTo(last[0], body.y);
    ctx.closePath();
    ctx.fillStyle = "rgba(0,0,0,.35)";
    ctx.fill();
    ctx.beginPath();
    ctx.moveTo(pts[0][0], pts[0][1]);
    for (const [x, y] of pts) ctx.lineTo(x, y);
    ctx.strokeStyle = "rgba(255,255,255,.7)";
    ctx.lineWidth = 1;
    ctx.stroke();
  }
}

/** The two fade handles: small squares on the clip's top edge at each fade's end. */
function drawFadeHandles(ctx: CanvasRenderingContext2D, r: Rect, d: ClipDraw, pxPerBeat: number, p: Palette) {
  if (d.clip.content.type !== "audio") return;
  const a = d.clip.content;
  for (const edge of ["in", "out"] as const) {
    const beats = d.fade?.edge === edge ? d.fade.beats : edge === "in" ? a.fade_in_beats : a.fade_out_beats;
    const cx = handleX(r, edge, beats, pxPerBeat);
    const x = Math.round(cx - HANDLE_PX / 2);
    const y = Math.round(r.y);
    ctx.fillStyle = d.fade?.edge === edge ? p.accent : "#fff";
    ctx.fillRect(x, y, HANDLE_PX, HANDLE_PX);
    ctx.fillStyle = "rgba(0,0,0,.6)";
    ctx.fillRect(x + 1, y + 1, HANDLE_PX - 2, HANDLE_PX - 2);
    ctx.fillStyle = d.fade?.edge === edge ? p.accent : "#fff";
    ctx.fillRect(x + 2, y + 2, HANDLE_PX - 4, HANDLE_PX - 4);
  }
}

/** An automatic crossfade: the overlap tinted, the earlier clip's fade-out and the later's fade-in as an X. */
function drawCrossfade(ctx: CanvasRenderingContext2D, x: Crossfade, s: LanesScene, p: Palette) {
  const a = s.clips[x.a];
  const b = s.clips[x.b];
  if (a.clip.content.type !== "audio" || b.clip.content.type !== "audio") return;
  const v = s.view;
  const r = clipRect({ start: x.start, length: x.end - x.start }, x.row, v);
  if (r.x > s.width || r.x + r.w < 0 || r.y > s.height || r.y + r.h < 0 || r.w < 2) return;
  const head = Math.min(14, r.h / 3);
  const body: Rect = { x: r.x, y: r.y + head + 2, w: r.w, h: r.h - head - 4 };
  if (body.h < 4) return;
  const overlaps = overlapsByIndex([x]);
  const fa = playedFades(a.clip.content, overlaps.get(x.a), a.fade);
  const fb = playedFades(b.clip.content, overlaps.get(x.b), b.fade);
  // Each curve in its own clip's frame, then only the part over the overlap is kept.
  const out = fadeCurvePoints({ ...body, x: beatToX(a.start, v) }, "out", fa, a.length, v.pxPerBeat);
  const inn = fadeCurvePoints({ ...body, x: beatToX(b.start, v) }, "in", fb, b.length, v.pxPerBeat);
  ctx.save();
  ctx.beginPath();
  ctx.rect(r.x, r.y, r.w, r.h);
  ctx.clip();
  ctx.fillStyle = "rgba(255,255,255,.07)";
  ctx.fillRect(r.x, body.y, r.w, body.h);
  ctx.lineWidth = 1.25;
  for (const [pts, style] of [
    [out, "rgba(255,255,255,.8)"],
    [inn, p.text],
  ] as const) {
    if (pts.length < 2) continue;
    ctx.beginPath();
    ctx.moveTo(pts[0][0], pts[0][1]);
    for (const [px, py] of pts) ctx.lineTo(px, py);
    ctx.strokeStyle = style;
    ctx.stroke();
  }
  ctx.restore();
}

export interface RulerScene {
  width: number;
  height: number;
  view: View;
  sig: TimeSig;
  meters?: readonly MeterChange[];
  loop: [number, number] | null;
  /** Beat under the pointer, drawn as a faint line. */
  hover?: number | null;
  /** Markers in time order (with a drag applied), and the one being dragged or hovered. */
  markers?: readonly Marker[];
  activeMarker?: Id | null;
  /** The section under the playhead, tinted in the marker strip. */
  section?: [number, number] | null;
}

/** Height of the loop strip at the top of the ruler. */
export const LOOP_STRIP = 10;

export function drawRuler(ctx: CanvasRenderingContext2D, s: RulerScene) {
  const p = palette();
  const { width: w, height: h, view: v } = s;
  ctx.fillStyle = p.laneAlt;
  ctx.fillRect(0, 0, w, h);
  ctx.fillStyle = p.lane;
  ctx.fillRect(0, 0, w, LOOP_STRIP);

  if (s.loop) {
    const x0 = beatToX(s.loop[0], v);
    const x1 = beatToX(s.loop[1], v);
    ctx.fillStyle = "rgba(78, 161, 211, 0.55)";
    ctx.fillRect(x0, 1, x1 - x0, LOOP_STRIP - 2);
    ctx.fillStyle = p.sel;
    ctx.fillRect(x0, 0, 2, h);
    ctx.fillRect(x1 - 2, 0, 2, h);
  }

  // Bar numbers and ticks live between the loop strip and the marker strip.
  const markersTop = h - MARKER_STRIP;
  const bar = beatsPerBar(s.sig);
  const every = labelEvery(v.pxPerBeat, bar);
  const step = gridStep(v.pxPerBeat, bar, 6);
  const runs = meterRuns(s.sig, s.meters);
  const lines = gridLines(runs, v.scrollX / v.pxPerBeat - step, (v.scrollX + w) / v.pxPerBeat, step, Math.round(step / bar));
  ctx.font = "10px 'JetBrains Mono', ui-monospace, monospace";
  ctx.textBaseline = "top";
  for (const { beat: b, bar: isBar, number } of lines) {
    const x = Math.round(beatToX(b, v)) + 0.5;
    const barNo = number - 1;
    const labelled = isBar && barNo % every === 0;
    ctx.fillStyle = labelled ? p.muted : p.line;
    const tick = labelled ? markersTop - LOOP_STRIP : isBar ? 8 : 4;
    ctx.fillRect(x - 0.5, markersTop - tick, 1, tick);
    if (labelled) {
      ctx.fillStyle = p.text;
      ctx.fillText(String(number), x + 3, LOOP_STRIP + 2);
    }
  }
  drawMarkerStrip(ctx, s, markersTop, p);
  ctx.fillStyle = p.line;
  ctx.fillRect(0, h - 1, w, 1);
  if (s.hover != null) {
    ctx.fillStyle = "rgba(255,255,255,.35)";
    ctx.fillRect(Math.round(beatToX(s.hover, v)), LOOP_STRIP, 1, markersTop - LOOP_STRIP);
  }
}

/** The marker strip: sections as alternating bands, each marker a coloured flag with its name. */
function drawMarkerStrip(ctx: CanvasRenderingContext2D, s: RulerScene, top: number, p: Palette) {
  const { width: w, view: v } = s;
  const markers = s.markers ?? [];
  ctx.fillStyle = p.bg;
  ctx.fillRect(0, top, w, MARKER_STRIP);
  ctx.fillStyle = p.line;
  ctx.fillRect(0, top, w, 1);
  if (s.section) {
    const x0 = beatToX(s.section[0], v);
    const x1 = beatToX(s.section[1], v);
    ctx.fillStyle = "rgba(255,255,255,.05)";
    ctx.fillRect(x0, top + 1, x1 - x0, MARKER_STRIP - 1);
  }
  ctx.font = "600 10px 'JetBrains Mono', ui-monospace, monospace";
  ctx.textBaseline = "middle";
  markers.forEach((m, i) => {
    const x = Math.round(beatToX(m.beat, v));
    const fw = flagWidth(markers, i, v);
    if (x + fw < 0 || x > w) return;
    const color = m.color || p.marker;
    const active = m.id === s.activeMarker;
    ctx.fillStyle = color;
    ctx.globalAlpha = active ? 0.45 : 0.22;
    ctx.fillRect(x, top + 1, fw, MARKER_STRIP - 1);
    ctx.globalAlpha = 1;
    ctx.fillRect(x, top + 1, active ? 2 : 1, MARKER_STRIP - 1);
    ctx.save();
    ctx.beginPath();
    ctx.rect(x + 3, top, Math.max(0, fw - 4), MARKER_STRIP);
    ctx.clip();
    ctx.fillStyle = active ? "#fff" : p.text;
    ctx.fillText(m.name, x + 4, top + MARKER_STRIP / 2 + 0.5);
    ctx.restore();
  });
  ctx.textBaseline = "top";
}

/** A clip's pitch range, kept per notes array (a new project brings new arrays). */
const ranges = new WeakMap<readonly Note[], [number, number]>();
function rangeOf(notes: readonly Note[]): [number, number] {
  let r = ranges.get(notes);
  if (!r) {
    let lo = Infinity;
    let hi = -Infinity;
    for (const n of notes) {
      if (n.pitch < lo) lo = n.pitch;
      if (n.pitch > hi) hi = n.pitch;
    }
    r = noteRange(notes.length ? [lo, hi] : []);
    ranges.set(notes, r);
  }
  return r;
}

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  const rr = Math.max(0, Math.min(r, w / 2, h / 2));
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

/** Largest occupancy grid (pixel columns × pitch rows) used to skip overlapping note previews. */
const MAX_CELLS = 1 << 20;
let cellBuf = new Uint8Array(0);
/** A zeroed occupancy grid of at least `n` cells, reused from clip to clip and frame to frame. */
function cellsFor(n: number): Uint8Array {
  if (cellBuf.length < n) cellBuf = new Uint8Array(Math.max(n, cellBuf.length * 2));
  const c = cellBuf.subarray(0, n);
  c.fill(0);
  return c;
}

/** `shade` results: a frame shades every clip's colour four times, and there are few colours. */
const shades = new Map<string, string>();

const inks = new Map<string, boolean>();

/** Whether a name on `hex` reads better dark than white: on a yellow or a light green, white is lost. */
export function darkInkOn(hex: string): boolean {
  const known = inks.get(hex);
  if (known !== undefined) return known;
  const [r, g, b] = (shade(hex, 0).match(/\d+/g) ?? ["0", "0", "0"]).map((v) => {
    const c = Number(v) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const dark = 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.38;
  if (inks.size >= 512) inks.clear();
  inks.set(hex, dark);
  return dark;
}

/** Lightens (amt > 0) or darkens (amt < 0) a #rgb / #rrggbb colour. */
export function shade(hex: string, amt: number): string {
  const key = `${hex}|${amt}`;
  let out = shades.get(key);
  if (out === undefined) {
    out = computeShade(hex, amt);
    if (shades.size >= 512) shades.clear();
    shades.set(key, out);
  }
  return out;
}

function computeShade(hex: string, amt: number): string {
  let h = hex.replace("#", "");
  if (h.length === 3) h = [...h].map((c) => c + c).join("");
  const n = parseInt(h.slice(0, 6), 16);
  if (!Number.isFinite(n) || h.length < 6) return hex;
  const ch = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((c) =>
    Math.round(amt >= 0 ? c + (255 - c) * amt : c * (1 + amt)),
  );
  return `rgb(${ch[0]}, ${ch[1]}, ${ch[2]})`;
}
