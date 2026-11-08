// Paints the chord track: chord names in a strip along the top of the note grid.

import type { ChordSpan } from "./chordTrack";
import { beatToX, KEYS_W, RULER_H, type View } from "./geometry";
import type { Palette } from "./draw";

export const CHORD_STRIP_H = 15;

export function drawChords(ctx: CanvasRenderingContext2D, spans: readonly ChordSpan[], v: View, pal: Palette, width: number): void {
  const y = RULER_H;
  ctx.font = "600 10px ui-monospace, monospace";
  ctx.textBaseline = "middle";
  for (const s of spans) {
    if (!s.name) continue;
    const x0 = Math.max(KEYS_W, beatToX(s.start, v));
    const x1 = Math.min(width, beatToX(s.end, v));
    if (x1 - x0 < 4) continue;
    ctx.fillStyle = "rgba(0,0,0,0.45)";
    ctx.fillRect(x0 + 1, y + 1, x1 - x0 - 2, CHORD_STRIP_H - 2);
    ctx.fillStyle = pal.accent;
    ctx.fillRect(x0 + 1, y + 1, 2, CHORD_STRIP_H - 2);
    ctx.save();
    ctx.beginPath();
    ctx.rect(x0, y, x1 - x0 - 2, CHORD_STRIP_H);
    ctx.clip();
    ctx.fillStyle = pal.text;
    ctx.fillText(s.name, x0 + 6, y + CHORD_STRIP_H / 2 + 0.5);
    ctx.restore();
  }
}
