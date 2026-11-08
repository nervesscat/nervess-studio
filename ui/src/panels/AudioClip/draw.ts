// Paints the audio clip editor on one canvas: ruler, grid, waveform (with fades, gain and the
// envelope applied), fade shapes and handles, the gain line and its points, the playhead.

import type { Beats, GainPoint, SamplePeaks } from "../../api/types";
import { dbToGain, peakLevel, PEAK_LEVELS } from "../Playlist/waveform";
import { shade } from "../Playlist/draw";
import type { Palette } from "../PianoRoll/draw";
import { formatDb } from "../../components/scale";
import {
  beatToX, contentSeconds, curveGain, envelopeDb, fadeGain, lineY, pointX, pointY, RULER_H, xToBeat,
  type Fades, type LineMap, type View,
} from "./geometry";
import { markerXs, type Hit } from "./transients";
import { clipColumns, type ClipWave } from "./wave";

export { readPalette, type Palette } from "../PianoRoll/draw";

/** Fade handle size in px. */
export const HANDLE = 8;

export interface Scene {
  view: View;
  /** Clip length in beats, its song start, beats per bar, tempo. */
  length: Beats;
  start: Beats;
  bar: number;
  bpm: number;
  color: string;
  peaks: SamplePeaks | "failed" | null;
  wave: Omit<ClipWave, "secondsPerPx">;
  /** Normalize's gain (1 when off). */
  normGain: number;
  gainDb: number;
  fades: Fades;
  envelope: readonly GainPoint[];
  selectedPoint: number;
  /** What the pointer is over, highlighted. */
  hot: "fadeIn" | "fadeOut" | "line" | number | null;
  /** Clip-local beat of the playhead, or null when outside the clip. */
  playhead: Beats | null;
  /** Detected transients (clip-local), drawn as thin markers; null when not shown. */
  transients?: readonly Hit[] | null;
}

/** The peak resolution the editor asks for at this zoom. */
export const editorPeakLevel = (v: View, bpm: number, step: number) => peakLevel((60 / (bpm * v.pxPerBeat)) * step, PEAK_LEVELS);

export function draw(ctx: CanvasRenderingContext2D, s: Scene, pal: Palette): void {
  const v = s.view;
  const { width: W, height: H } = v;
  const dpr = Math.max(1, ctx.getTransform().a);
  const step = 1 / dpr;
  const x0 = beatToX(0, v);
  const x1 = beatToX(s.length, v);
  const top = RULER_H;
  const waveH = H - top;
  const mid = top + waveH / 2;
  const half = waveH / 2 - 4;

  ctx.fillStyle = pal.bg;
  ctx.fillRect(0, 0, W, H);
  // The clip's body.
  ctx.fillStyle = pal.panel;
  ctx.fillRect(x0, top, x1 - x0, waveH);

  // ---- Grid: bars strong, beats faint (song time, so it lines up with the playlist) ----
  const firstBeat = Math.floor(s.start + xToBeat(0, v));
  const lastBeat = Math.ceil(s.start + xToBeat(W, v));
  const beatStep = v.pxPerBeat >= 10 ? 1 : s.bar * Math.max(1, Math.ceil(40 / (v.pxPerBeat * s.bar)));
  ctx.font = "10px sans-serif";
  ctx.textBaseline = "middle";
  for (let b = Math.floor(firstBeat / beatStep) * beatStep; b <= lastBeat; b += beatStep) {
    const x = Math.round(beatToX(b - s.start, v)) + 0.5;
    const isBar = Math.abs(b / s.bar - Math.round(b / s.bar)) < 1e-6;
    ctx.fillStyle = isBar ? pal.line : pal.panel2;
    ctx.fillRect(x - 0.5, top, 1, waveH);
    if (isBar) {
      ctx.fillStyle = pal.muted;
      ctx.fillText(String(Math.round(b / s.bar) + 1), x + 3, RULER_H / 2);
    }
  }
  // Centre line.
  ctx.fillStyle = pal.line;
  ctx.fillRect(x0, Math.round(mid), x1 - x0, 1);

  // ---- Waveform ----
  if (s.peaks === "failed") {
    ctx.fillStyle = pal.muted;
    ctx.fillText("sample not found", Math.max(x0, 0) + 8, mid - 12);
  } else if (s.peaks) {
    const spp = secondsPerBeatPx(v, s.bpm);
    const xs = Math.round(x0 * dpr) / dpr;
    const cols = clipColumns(s.peaks, { ...s.wave, secondsPerPx: spp }, Math.max(0, -xs), Math.min(x1 - x0, W - xs), step);
    const m = lineMap(s);
    // The file as recorded, dim; over it the sound as the clip plays it.
    ctx.fillStyle = shade(s.color, -0.45);
    ctx.beginPath();
    for (const c of cols) {
      const y0 = mid - c.hi * half;
      ctx.rect(xs + c.x, y0, step, Math.max(step, (c.hi - c.lo) * half));
    }
    ctx.fill();
    ctx.fillStyle = shade(s.color, 0.35);
    ctx.beginPath();
    for (const c of cols) {
      const b = (c.x + step / 2) / v.pxPerBeat;
      const q = contentSeconds(b, m.offsetSeconds, s.bpm);
      const g = dbToGain(s.gainDb + envelopeDb(s.envelope, q)) * s.normGain * fadeGain(s.fades, b, s.length);
      const hi = Math.max(-1, Math.min(1, c.hi * g));
      const lo = Math.max(-1, Math.min(1, c.lo * g));
      const y0 = mid - hi * half;
      ctx.rect(xs + c.x, y0, step, Math.max(step, (hi - lo) * half));
    }
    ctx.fill();
  }

  // ---- Transient markers: brighter for stronger hits ----
  if (s.transients) {
    ctx.fillStyle = pal.accent2;
    for (const m of markerXs(s.transients, v)) {
      ctx.globalAlpha = 0.35 + 0.65 * m.strength;
      ctx.fillRect(m.x - 0.5, top, 1, waveH);
    }
    ctx.globalAlpha = 1;
  }

  // ---- Fades: shade over what they take away, the curve, the handles ----
  drawFade(ctx, s, "in", pal);
  drawFade(ctx, s, "out", pal);

  // ---- Gain line and envelope points ----
  const m = lineMap(s);
  const hotLine = s.hot === "line";
  ctx.strokeStyle = hotLine ? pal.text : pal.accent;
  ctx.lineWidth = hotLine ? 1.5 : 1;
  ctx.beginPath();
  ctx.moveTo(x0, lineY(s.envelope, x0, m));
  for (const p of s.envelope) {
    const px = pointX(p, m);
    if (px > x0 && px < x1) ctx.lineTo(px, pointY(p, m));
  }
  ctx.lineTo(x1, lineY(s.envelope, x1, m));
  ctx.stroke();
  s.envelope.forEach((p, i) => {
    const px = pointX(p, m);
    if (px < x0 - 1 || px > x1 + 1) return;
    const py = pointY(p, m);
    const on = i === s.selectedPoint;
    ctx.fillStyle = on ? pal.accent : pal.bg;
    ctx.strokeStyle = on || s.hot === i ? pal.text : pal.accent;
    ctx.fillRect(px - 3, py - 3, 6, 6);
    ctx.strokeRect(px - 2.5, py - 2.5, 5, 5);
  });
  // Readout: the clip gain (and the selected point's dB).
  const label =
    `gain ${formatDb(s.gainDb)}` + (s.envelope[s.selectedPoint] ? `  ·  point ${formatDb(s.envelope[s.selectedPoint].db)}` : "");
  ctx.fillStyle = pal.accent;
  const ly = Math.min(H - 8, Math.max(top + 10, lineY(s.envelope, Math.max(x0, 0) + 6, m) - 9));
  ctx.fillText(label, Math.max(x0, 0) + 6, ly);

  // ---- Edges, ruler, playhead ----
  ctx.fillStyle = shade(s.color, 0.1);
  ctx.fillRect(Math.round(x0), top, 1, waveH);
  ctx.fillRect(Math.round(x1) - 1, top, 1, waveH);
  ctx.fillStyle = pal.line;
  ctx.fillRect(0, RULER_H - 1, W, 1);
  ctx.fillStyle = shade(s.color, -0.2);
  ctx.globalAlpha = 0.55;
  ctx.fillRect(x0, RULER_H - 3, x1 - x0, 2);
  ctx.globalAlpha = 1;
  if (s.playhead !== null) {
    const x = Math.round(beatToX(s.playhead, v)) + 0.5;
    ctx.fillStyle = pal.text;
    ctx.fillRect(x - 0.5, 0, 1, H);
  }
}

const secondsPerBeatPx = (v: View, bpm: number) => 60 / (Math.max(1e-6, bpm) * v.pxPerBeat);

export const lineMap = (s: Pick<Scene, "view" | "wave" | "bpm" | "gainDb">): LineMap => ({
  view: s.view,
  offsetSeconds: s.wave.offsetSeconds,
  bpm: s.bpm,
  gainDb: s.gainDb,
});

function drawFade(ctx: CanvasRenderingContext2D, s: Scene, edge: "in" | "out", pal: Palette) {
  const v = s.view;
  const len = edge === "in" ? s.fades.inBeats : s.fades.outBeats;
  const curve = edge === "in" ? s.fades.inCurve : s.fades.outCurve;
  const top = RULER_H;
  const bottom = v.height;
  const hx = beatToX(edge === "in" ? len : s.length - len, v);
  if (len > 0) {
    const a = edge === "in" ? beatToX(0, v) : hx;
    const b = edge === "in" ? hx : beatToX(s.length, v);
    const n = Math.max(2, Math.min(256, Math.ceil(Math.abs(b - a) / 2)));
    const ys: [number, number][] = [];
    for (let i = 0; i <= n; i++) {
      const t = i / n;
      const g = curveGain(curve, edge === "in" ? t : 1 - t);
      ys.push([a + (b - a) * t, bottom - g * (bottom - top)]);
    }
    ctx.fillStyle = "rgba(0,0,0,.35)";
    ctx.beginPath();
    ctx.moveTo(a, top);
    for (const [x, y] of ys) ctx.lineTo(x, y);
    ctx.lineTo(b, top);
    ctx.closePath();
    ctx.fill();
    ctx.strokeStyle = pal.accent2;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ys.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
    ctx.stroke();
  }
  const hot = s.hot === (edge === "in" ? "fadeIn" : "fadeOut");
  ctx.fillStyle = hot ? pal.text : pal.accent2;
  ctx.fillRect(Math.round(hx - HANDLE / 2), top, HANDLE, HANDLE);
  ctx.strokeStyle = pal.bg;
  ctx.strokeRect(Math.round(hx - HANDLE / 2) + 0.5, top + 0.5, HANDLE - 1, HANDLE - 1);
}
