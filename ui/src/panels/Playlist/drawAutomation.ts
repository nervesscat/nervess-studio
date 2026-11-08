// Drawing automation lanes on the playlist canvas, over the lanes drawLanes painted.

import type { AutomationPoint } from "../../api/types";
import { valueAt, valueToY, type LaneRange } from "./automation";
import { palette } from "./draw";
import { beatToX, rowTop, type View } from "./geometry";

export interface AutomationDraw {
  row: number;
  color: string;
  points: readonly AutomationPoint[];
  range: LaneRange;
  enabled: boolean;
  /** Point under the pointer or being dragged. */
  hot?: number | null;
}

/** Lanes with their curve and points; "automate…" rows as a dim band. */
export function drawAutomation(ctx: CanvasRenderingContext2D, w: number, h: number, v: View, lanes: readonly AutomationDraw[], addRows: readonly number[]) {
  const p = palette();
  for (const row of addRows) {
    const y = rowTop(row, v);
    if (y > h || y + v.trackH < 0) continue;
    ctx.fillStyle = p.bg;
    ctx.globalAlpha = 0.55;
    ctx.fillRect(0, y, w, v.trackH - 1);
    ctx.globalAlpha = 1;
  }
  for (const l of lanes) {
    const y0 = rowTop(l.row, v);
    if (y0 > h || y0 + v.trackH < 0) continue;
    const H = v.trackH - 1;
    // A darker band, so lanes read as part of the track above.
    ctx.fillStyle = p.bg;
    ctx.globalAlpha = 0.45;
    ctx.fillRect(0, y0, w, H);
    ctx.globalAlpha = 1;
    const toY = (val: number) => valueToY(val, l.range, y0, H);
    // The manual value as a dashed guide while there are no points.
    if (!l.points.length) {
      ctx.strokeStyle = l.color;
      ctx.globalAlpha = 0.5;
      ctx.setLineDash([4, 4]);
      ctx.beginPath();
      ctx.moveTo(0, Math.round(toY(l.range.value)) + 0.5);
      ctx.lineTo(w, Math.round(toY(l.range.value)) + 0.5);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.globalAlpha = 1;
      continue;
    }
    // The curve, sampled every 2 px (curved segments bend), with a fill under it.
    const first = v.scrollX / v.pxPerBeat;
    ctx.beginPath();
    let started = false;
    for (let x = -2; x <= w + 2; x += 2) {
      const beat = first + x / v.pxPerBeat;
      const yy = toY(valueAt(l.points, beat, l.range.value));
      if (!started) {
        ctx.moveTo(x, yy);
        started = true;
      } else ctx.lineTo(x, yy);
    }
    ctx.strokeStyle = l.color;
    ctx.globalAlpha = l.enabled ? 1 : 0.35;
    ctx.lineWidth = 1.5;
    ctx.stroke();
    ctx.lineTo(w + 2, y0 + H);
    ctx.lineTo(-2, y0 + H);
    ctx.closePath();
    ctx.fillStyle = l.color;
    ctx.globalAlpha = l.enabled ? 0.12 : 0.05;
    ctx.fill();
    ctx.globalAlpha = 1;
    ctx.lineWidth = 1;
    // Points
    l.points.forEach((pt, i) => {
      const x = beatToX(pt.beat, v);
      if (x < -6 || x > w + 6) return;
      const yy = toY(pt.value);
      const r = i === l.hot ? 4.5 : 3;
      ctx.fillStyle = i === l.hot ? p.text : l.color;
      ctx.fillRect(Math.round(x - r), Math.round(yy - r), r * 2, r * 2);
      ctx.strokeStyle = p.bg;
      ctx.strokeRect(Math.round(x - r) + 0.5, Math.round(yy - r) + 0.5, r * 2 - 1, r * 2 - 1);
    });
  }
}
