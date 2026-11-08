// Paints a controller lane (pitch bend, aftertouch, a CC) under the piano roll: the value scale
// on the left, the beat grid, the curve with its breakpoints, and the gesture being drawn.

import type { ControlPoint, Controller } from "../../api/types";
import { formatValue, isBipolar, neutralOf, rangeOf, valueToY, type LaneBox } from "./controllerLane";
import { mix, type Palette } from "./draw";
import { beatToX, KEYS_W, type Rect, type View } from "./geometry";

export interface LaneScene {
  /** The roll's view (time axis); the lane's own height is `height`. */
  view: View;
  height: number;
  controller: Controller;
  label: string;
  /** What to draw: the clip's points, or the gesture's preview. */
  points: readonly ControlPoint[];
  selected: ReadonlySet<number>;
  color: string;
  clipLength: number;
  grid: number;
  bar: number;
  playhead: number | null;
  marquee: Rect | null;
  /** A value under the pointer, shown on the scale. */
  hover: { y: number; value: number } | null;
}

export function drawLane(ctx: CanvasRenderingContext2D, s: LaneScene, pal: Palette): void {
  const v = s.view;
  const W = v.width;
  const H = s.height;
  const box: LaneBox = { top: 0, height: H };
  const c = s.controller;
  const y = (val: number) => valueToY(val, c, box);
  const firstBeat = v.scrollBeat;
  const lastBeat = v.scrollBeat + (W - KEYS_W) / v.beatPx;

  ctx.fillStyle = pal.panel;
  ctx.fillRect(0, 0, W, H);

  ctx.save();
  ctx.beginPath();
  ctx.rect(KEYS_W, 0, W - KEYS_W, H);
  ctx.clip();
  const lines = (step: number, style: string) => {
    if (step <= 0 || step * v.beatPx < 5) return;
    ctx.fillStyle = style;
    for (let b = Math.ceil(firstBeat / step - 1e-9) * step; b <= lastBeat; b += step) ctx.fillRect(Math.round(beatToX(b, v)), 0, 1, H);
  };
  lines(s.grid > 0 && s.grid < 1 ? s.grid : 0, "rgba(255,255,255,0.025)");
  lines(1, "rgba(255,255,255,0.06)");
  lines(s.bar, pal.line);

  // Range guides: the centre for pitch bend, the half way otherwise.
  const [lo, hi] = rangeOf(c);
  const mid = (lo + hi) / 2;
  ctx.fillStyle = isBipolar(c) ? pal.muted : "rgba(255,255,255,0.06)";
  ctx.globalAlpha = isBipolar(c) ? 0.6 : 1;
  ctx.fillRect(KEYS_W, Math.round(y(mid)), W - KEYS_W, 1);
  ctx.globalAlpha = 1;

  const endX = beatToX(s.clipLength, v);
  if (endX < W) {
    ctx.fillStyle = "rgba(0,0,0,0.35)";
    ctx.fillRect(Math.max(KEYS_W, endX), 0, W - Math.max(KEYS_W, endX), H);
  }

  // The curve: flat before the first point and after the last, filled to its rest line.
  const ps = s.points;
  if (ps.length) {
    const base = y(isBipolar(c) ? 0 : lo);
    const x0 = KEYS_W - 1;
    const pts: [number, number][] = [[x0, y(ps[0].value)], ...ps.map((p): [number, number] => [beatToX(p.beat, v), y(p.value)]), [W + 1, y(ps[ps.length - 1].value)]];
    ctx.beginPath();
    ctx.moveTo(x0, base);
    for (const [px, py] of pts) ctx.lineTo(px, py);
    ctx.lineTo(W + 1, base);
    ctx.closePath();
    ctx.fillStyle = s.color;
    ctx.globalAlpha = 0.22;
    ctx.fill();
    ctx.globalAlpha = 1;
    ctx.beginPath();
    pts.forEach(([px, py], i) => (i ? ctx.lineTo(px, py) : ctx.moveTo(px, py)));
    ctx.strokeStyle = s.color;
    ctx.lineWidth = 1.5;
    ctx.stroke();
    ctx.lineWidth = 1;
    const sel = mix(s.color, "#ffffff", 0.6);
    ps.forEach((p, i) => {
      const px = beatToX(p.beat, v);
      if (px < KEYS_W - 4 || px > W + 4) return;
      const py = y(p.value);
      const on = s.selected.has(i);
      ctx.fillStyle = on ? sel : pal.bg;
      ctx.strokeStyle = on ? "#ffffff" : s.color;
      ctx.fillRect(px - 2.5, py - 2.5, 5, 5);
      ctx.strokeRect(px - 2.5, py - 2.5, 5, 5);
    });
  } else {
    // No lane yet: where the controller rests.
    ctx.strokeStyle = pal.muted;
    ctx.setLineDash([3, 4]);
    ctx.beginPath();
    ctx.moveTo(KEYS_W, Math.round(y(neutralOf(c))) + 0.5);
    ctx.lineTo(W, Math.round(y(neutralOf(c))) + 0.5);
    ctx.stroke();
    ctx.setLineDash([]);
  }

  if (s.marquee) {
    const m = s.marquee;
    ctx.fillStyle = "rgba(78,161,211,0.12)";
    ctx.strokeStyle = pal.accent2;
    const [x, yy, w, h] = [Math.min(m.x0, m.x1), Math.min(m.y0, m.y1), Math.abs(m.x1 - m.x0), Math.abs(m.y1 - m.y0)];
    ctx.fillRect(x, yy, w, h);
    ctx.strokeRect(x + 0.5, yy + 0.5, w, h);
  }
  if (s.playhead !== null) {
    const px = Math.round(beatToX(s.playhead, v)) + 0.5;
    ctx.strokeStyle = pal.accent;
    ctx.beginPath();
    ctx.moveTo(px, 0);
    ctx.lineTo(px, H);
    ctx.stroke();
  }
  ctx.restore();

  // ---- The scale ----
  ctx.fillStyle = pal.panel2;
  ctx.fillRect(0, 0, KEYS_W, H);
  ctx.fillStyle = pal.line;
  ctx.fillRect(KEYS_W - 1, 0, 1, H);
  ctx.fillRect(0, 0, W, 1);
  ctx.font = "9px sans-serif";
  ctx.fillStyle = pal.muted;
  ctx.textBaseline = "top";
  ctx.fillText(formatValue(c, hi), 4, 3);
  ctx.textBaseline = "bottom";
  ctx.fillText(formatValue(c, lo), 4, H - 2);
  if (H >= 48) {
    ctx.textBaseline = "middle";
    ctx.fillText(formatValue(c, mid), 4, y(mid));
  }
  if (s.hover) {
    // Over the scale's labels, on its own backing.
    ctx.textBaseline = "middle";
    const ty = Math.min(H - 6, Math.max(6, s.hover.y));
    ctx.fillStyle = pal.panel2;
    ctx.fillRect(1, ty - 6, KEYS_W - 2, 12);
    ctx.fillStyle = pal.accent;
    ctx.fillRect(KEYS_W - 5, Math.round(ty), 4, 1);
    ctx.fillStyle = pal.text;
    ctx.fillText(formatValue(c, s.hover.value), 4, ty);
  }
}
