// Paints the piano roll on one canvas: ruler, keyboard, note grid and velocity lane.

import { tint } from "./ghosts";
import type { Id, Note } from "../../api/types";
import { drumLabel } from "./drummap";
import type { ChordSpan } from "./chordTrack";
import { drawChords } from "./drawChords";
import {
  beatToX, drumW, gridBottom, inScale, isBlackKey, KEYS_W, pitchName, pitchOfRow, pitchToY, rowOfPitch, RULER_H, topRow, VEL_H, type Rect,
  type View,
} from "./geometry";

export interface Palette {
  bg: string;
  panel: string;
  panel2: string;
  line: string;
  text: string;
  muted: string;
  accent: string;
  accent2: string;
}

export function readPalette(el: Element): Palette {
  const s = getComputedStyle(el);
  const v = (n: string, f: string) => s.getPropertyValue(n).trim() || f;
  return {
    bg: v("--bg", "#15171a"),
    panel: v("--panel", "#1d2024"),
    panel2: v("--panel-2", "#252930"),
    line: v("--line", "#31363e"),
    text: v("--text", "#d8dce2"),
    muted: v("--muted", "#8a919c"),
    accent: v("--accent", "#e0a030"),
    accent2: v("--accent-2", "#4ea1d3"),
  };
}

export interface Scene {
  view: View;
  notes: readonly Note[];
  /** The track's other clips' notes, drawn dimmed behind (beats in this clip's time). */
  /** Other clips' notes, with their track's colour when it is known. */
  ghosts: readonly (Note & { color?: string })[];
  selected: ReadonlySet<Id>;
  /** Track colour for the notes. */
  color: string;
  clipLength: number;
  /** Name the velocity lane (the lane picker stands there otherwise). */
  velocityLabel?: boolean;
  /** Snap step in beats (0 = off) and beats per bar. */
  grid: number;
  bar: number;
  scaleRoot: number;
  scale: string;
  marquee: Rect | null;
  /** The velocity ramp being drawn, in canvas pixels. */
  rampLine?: Rect | null;
  /** Paste position, in beats. */
  cursor: number;
  /** Key being auditioned / hovered on the keyboard. */
  pressedKey: number | null;
  hoverPitch: number | null;
  /** Transport position relative to the clip start, or null when outside it. */
  playhead: number | null;
  /**
   * While some notes are dragged (or just committed), `notes` split in two: the ones that stay
   * put, kept the same between pointer moves so their cached tiles hold, and the moving ones,
   * drawn over them.
   */
  layers?: { still: readonly Note[]; moving: readonly Note[] } | null;
  /** The transport's loop region in this clip's time (beats), or null. */
  loop?: readonly [number, number] | null;
  /** The chord track, named along the top of the grid (off: null). */
  chords?: readonly ChordSpan[] | null;
}

export function draw(ctx: CanvasRenderingContext2D, s: Scene, pal: Palette): void {
  const v = s.view;
  const { width: W, height: H } = v;
  const gb = gridBottom(v);
  // Rows on screen (unfolded, a row is its pitch; see rows.ts).
  const top = topRow(v);
  const firstRow = Math.max(0, Math.floor(v.topPitch - (gb - RULER_H) / v.keyH));
  const lastRow = Math.min(top, Math.ceil(v.topPitch));
  const folded = !!v.rows;
  const firstBeat = v.scrollBeat;
  const lastBeat = v.scrollBeat + (W - KEYS_W) / v.beatPx;
  const scaled = s.scale !== "Chromatic";

  ctx.fillStyle = pal.bg;
  ctx.fillRect(0, 0, W, H);

  // ---- Grid rows ----
  ctx.save();
  ctx.beginPath();
  ctx.rect(KEYS_W, RULER_H, W - KEYS_W, gb - RULER_H);
  ctx.clip();
  for (let r = firstRow; r <= lastRow; r++) {
    const p = pitchOfRow(r, v);
    const y = pitchToY(p, v);
    const out = scaled && !inScale(p, s.scaleRoot, s.scale);
    const root = scaled && (((p - s.scaleRoot) % 12) + 12) % 12 === 0;
    ctx.fillStyle = root ? mix(pal.panel2, pal.accent2, 0.12) : out ? pal.bg : isBlackKey(p) && !scaled ? mix(pal.bg, pal.panel, 0.5) : pal.panel;
    ctx.fillRect(KEYS_W, y, W - KEYS_W, v.keyH);
    if (p === s.hoverPitch) {
      ctx.fillStyle = "rgba(255,255,255,0.035)";
      ctx.fillRect(KEYS_W, y, W - KEYS_W, v.keyH);
    }
    ctx.fillStyle = p % 12 === 0 && !folded ? pal.line : "rgba(0,0,0,0.25)";
    ctx.fillRect(KEYS_W, Math.round(y + v.keyH) - 1, W - KEYS_W, 1);
  }

  // ---- Grid columns: subdivisions, beats, bars ----
  const lines = (step: number, style: string) => {
    if (step <= 0 || step * v.beatPx < 5) return;
    ctx.fillStyle = style;
    // Counted in each bar, as the ruler does: a bar of 7/8 holds three quarters and a half.
    for (let from = Math.floor(firstBeat / s.bar) * s.bar; from <= lastBeat; from += s.bar) {
      for (let b = from; b < from + s.bar - 1e-6 && b <= lastBeat; b += step) {
        if (b >= firstBeat - 1e-9) ctx.fillRect(Math.round(beatToX(b, v)), RULER_H, 1, gb - RULER_H);
      }
    }
  };
  lines(s.grid > 0 && s.grid < 1 ? s.grid : 0, "rgba(255,255,255,0.025)");
  lines(1, "rgba(255,255,255,0.06)");
  lines(s.bar, pal.line);

  // Past the clip's end.
  const endX = beatToX(s.clipLength, v);
  if (endX < W) {
    ctx.fillStyle = "rgba(0,0,0,0.35)";
    ctx.fillRect(Math.max(KEYS_W, endX), RULER_H, W - Math.max(KEYS_W, endX), gb - RULER_H);
  }

  // ---- Ghost notes ----
  for (const n of s.ghosts) {
    const row = rowOfPitch(n.pitch, v);
    if (!(row >= firstRow && row <= lastRow)) continue;
    const x0 = beatToX(n.start, v);
    const x1 = v.drums ? x0 + drumW(v) : beatToX(n.start + n.length, v);
    if (x1 < KEYS_W || x0 > W) continue;
    const y = pitchToY(n.pitch, v);
    ctx.fillStyle = n.color ? tint(n.color, 0.12) : "rgba(255,255,255,0.06)";
    ctx.fillRect(x0 + 0.5, y + 1, Math.max(2, x1 - x0 - 1), v.keyH - 2);
    ctx.strokeStyle = n.color ? tint(n.color, 0.4) : "rgba(255,255,255,0.16)";
    ctx.strokeRect(x0 + 1, y + 1.5, Math.max(1, x1 - x0 - 2), v.keyH - 3);
  }

  // ---- Notes ----
  const dx = KEYS_W - v.scrollBeat * v.beatPx;
  const grid = { x: KEYS_W, y: RULER_H, w: W - KEYS_W, h: gb - RULER_H };
  const dy = RULER_H + (v.topPitch - top) * v.keyH;
  const still = s.layers ? { ...s, notes: s.layers.still } : s;
  const moving = s.layers ? { ...s, notes: s.layers.moving } : null;
  const noteKey = [still.notes, s.selected, s.color, s.clipLength, v.beatPx, v.keyH, v.rows, v.drums];
  tiled(ctx, noteTiles, noteKey, grid, dx, dy, (c, x0, y0, x1, y1) => paintNotes(c, still, x0, y0, x1, y1));
  if (moving) direct(ctx, grid, dx, dy, (c, x0, y0, x1, y1) => paintNotes(c, moving, x0, y0, x1, y1));

  if (s.marquee) {
    const m = s.marquee;
    ctx.fillStyle = "rgba(78,161,211,0.12)";
    ctx.strokeStyle = pal.accent2;
    const [x, y, w, h] = [Math.min(m.x0, m.x1), Math.min(m.y0, m.y1), Math.abs(m.x1 - m.x0), Math.abs(m.y1 - m.y0)];
    ctx.fillRect(x, y, w, h);
    ctx.strokeRect(x + 0.5, y + 0.5, w, h);
  }

  // Paste position.
  const cx = Math.round(beatToX(s.cursor, v)) + 0.5;
  ctx.strokeStyle = pal.accent2;
  ctx.setLineDash([3, 3]);
  ctx.beginPath();
  ctx.moveTo(cx, RULER_H);
  ctx.lineTo(cx, gb);
  ctx.stroke();
  ctx.setLineDash([]);
  if (s.playhead !== null) {
    const px = Math.round(beatToX(s.playhead, v)) + 0.5;
    ctx.strokeStyle = pal.accent;
    ctx.beginPath();
    ctx.moveTo(px, RULER_H);
    ctx.lineTo(px, gb);
    ctx.stroke();
  }
  if (s.chords) drawChords(ctx, s.chords, v, pal, W);
  ctx.restore();

  // ---- Ruler ----
  ctx.save();
  ctx.beginPath();
  ctx.rect(KEYS_W, 0, W - KEYS_W, RULER_H);
  ctx.clip();
  ctx.fillStyle = pal.panel2;
  ctx.fillRect(KEYS_W, 0, W - KEYS_W, RULER_H);
  if (s.loop) {
    const lx0 = beatToX(s.loop[0], v);
    const lx1 = beatToX(s.loop[1], v);
    if (lx1 > KEYS_W && lx0 < W) {
      ctx.fillStyle = pal.accent2;
      ctx.globalAlpha = 0.35;
      ctx.fillRect(lx0, 0, lx1 - lx0, RULER_H);
      ctx.globalAlpha = 1;
      ctx.fillRect(lx0, 0, Math.max(1, lx1 - lx0), 2);
    }
  }
  ctx.fillStyle = pal.line;
  ctx.fillRect(KEYS_W, RULER_H - 1, W - KEYS_W, 1);
  ctx.font = "10px sans-serif";
  ctx.textBaseline = "middle";
  const labelEvery = Math.max(1, Math.ceil(40 / (s.bar * v.beatPx)));
  for (let b = Math.floor(firstBeat / s.bar) * s.bar; b <= lastBeat; b += s.bar) {
    const x = Math.round(beatToX(b, v));
    const barNo = Math.round(b / s.bar);
    ctx.fillStyle = pal.muted;
    ctx.fillRect(x, 8, 1, RULER_H - 8);
    if (v.beatPx >= 12) for (let k = 1; k < s.bar; k++) ctx.fillRect(Math.round(beatToX(b + k, v)), RULER_H - 5, 1, 4);
    if (barNo % labelEvery === 0) {
      ctx.fillStyle = pal.text;
      ctx.fillText(String(barNo + 1), x + 3, 7);
    }
  }
  // Clip end handle.
  ctx.fillStyle = pal.accent;
  ctx.beginPath();
  ctx.moveTo(endX, 2);
  ctx.lineTo(endX, RULER_H - 1);
  ctx.lineTo(endX - 8, 2);
  ctx.closePath();
  ctx.fill();
  ctx.fillStyle = pal.accent2;
  ctx.beginPath();
  ctx.moveTo(cx - 4, RULER_H - 6);
  ctx.lineTo(cx + 4, RULER_H - 6);
  ctx.lineTo(cx, RULER_H - 1);
  ctx.closePath();
  ctx.fill();
  ctx.restore();

  // ---- Keyboard ----
  ctx.save();
  ctx.beginPath();
  ctx.rect(0, RULER_H, KEYS_W, gb - RULER_H);
  ctx.clip();
  if (folded) paintRowKeys(ctx, s, firstRow, lastRow, pal);
  for (let r = firstRow; r <= lastRow && !folded; r++) {
    const p = r;
    const y = pitchToY(p, v);
    const black = isBlackKey(p);
    const pressed = p === s.pressedKey;
    ctx.fillStyle = pressed ? pal.accent2 : black ? "#1a1c20" : p === s.hoverPitch ? "#f2f2f2" : "#d9dbde";
    ctx.fillRect(0, y, black ? KEYS_W * 0.62 : KEYS_W, v.keyH);
    if (black && !pressed) {
      ctx.fillStyle = "#d9dbde";
      ctx.fillRect(KEYS_W * 0.62, y, KEYS_W * 0.38, v.keyH);
    }
    ctx.fillStyle = "rgba(0,0,0,0.35)";
    if (!black && (p % 12 === 0 || p % 12 === 5)) ctx.fillRect(0, Math.round(y + v.keyH) - 1, KEYS_W, 1);
    if (p % 12 === 0 && v.keyH >= 8) {
      ctx.fillStyle = "#333";
      ctx.font = `${Math.min(10, v.keyH)}px sans-serif`;
      ctx.textBaseline = "middle";
      ctx.fillText(pitchName(p), KEYS_W - 24, y + v.keyH / 2 + 0.5);
    }
  }
  ctx.fillStyle = pal.line;
  ctx.fillRect(KEYS_W - 1, RULER_H, 1, gb - RULER_H);
  ctx.restore();

  // ---- Velocity lane ----
  ctx.fillStyle = pal.panel;
  ctx.fillRect(0, gb, W, VEL_H);
  ctx.fillStyle = pal.line;
  ctx.fillRect(0, gb, W, 1);
  ctx.fillStyle = pal.muted;
  ctx.font = "9px sans-serif";
  ctx.textBaseline = "top";
  if (s.velocityLabel) ctx.fillText("VEL", 6, gb + 6);
  const lane = { x: KEYS_W, y: gb + 1, w: W - KEYS_W, h: VEL_H - 1 };
  tiled(ctx, velocityTiles, [still.notes, s.selected, s.color, v.beatPx], lane, dx, gb, (c, x0, _y0, x1, _y1, ox) =>
    paintVelocities(c, still, x0, x1, ox),
  );
  if (moving) direct(ctx, lane, dx, gb, (c, x0, _y0, x1, _y1, ox) => paintVelocities(c, moving, x0, x1, ox));
  if (s.rampLine) {
    const r = s.rampLine;
    ctx.strokeStyle = pal.accent;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.moveTo(r.x0, r.y0);
    ctx.lineTo(r.x1, r.y1);
    ctx.stroke();
    ctx.lineWidth = 1;
  }

  ctx.fillStyle = pal.panel2;
  ctx.fillRect(0, 0, KEYS_W, RULER_H);
}

/**
 * The key strip of a folded view: one labelled key per shown row (rows are not contiguous, so
 * no piano drawing), with GM drum names in drum map mode.
 */
function paintRowKeys(ctx: CanvasRenderingContext2D, s: Scene, firstRow: number, lastRow: number, pal: Palette) {
  const v = s.view;
  ctx.font = `${Math.min(10, Math.max(7, v.keyH - 2))}px sans-serif`;
  ctx.textBaseline = "middle";
  for (let r = firstRow; r <= lastRow; r++) {
    const p = pitchOfRow(r, v);
    const y = pitchToY(p, v);
    const black = !v.drums && isBlackKey(p);
    ctx.fillStyle = p === s.pressedKey ? pal.accent2 : black ? "#2a2d33" : p === s.hoverPitch ? "#f2f2f2" : "#d9dbde";
    ctx.fillRect(0, y, KEYS_W, v.keyH);
    ctx.fillStyle = "rgba(0,0,0,0.35)";
    ctx.fillRect(0, Math.round(y + v.keyH) - 1, KEYS_W, 1);
    if (v.keyH >= 7) {
      ctx.fillStyle = black ? "#d9dbde" : "#333";
      const label = (v.drums ? drumLabel(p) : null) ?? pitchName(p);
      ctx.fillText(label, 3, y + v.keyH / 2 + 0.5, KEYS_W - 5);
    }
  }
}

/** Side of a cached tile, in device pixels. */
const TILE = 256;
/** New tiles made per paint and layer: the rest of what is missing is drawn directly. */
const TILES_PER_PAINT = 2;

interface Tiles {
  key: readonly unknown[];
  tiles: Map<string, HTMLCanvasElement>;
  /** Tile canvases out of use, painted again rather than allocated. */
  spare: HTMLCanvasElement[];
}
const noteTiles = new WeakMap<CanvasRenderingContext2D, Tiles>();
const velocityTiles = new WeakMap<CanvasRenderingContext2D, Tiles>();

/**
 * Draws a layer from cached tiles. With thousands of notes, the notes and their velocity stems
 * are most of a frame's raster work, yet they only change with `key` (the notes, selection,
 * zoom...): hovering, scrolling, the cursor or the playhead just copy tiles in. Tiles are made
 * a few per paint and the parts still missing are drawn directly, so no frame pays for many at
 * once; a paint that changes `key` (zooming, dragging notes) draws it all directly, as before.
 *
 * The layer has its own CSS-px space whose origin is at (`dx`, `dy`) on screen; `paint` draws
 * it there, culled to the box (x0, y0)-(x1, y1), with the origin at `ox` on screen. Only `clip`
 * (screen CSS px) is drawn into.
 */
function tiled(
  ctx: CanvasRenderingContext2D,
  layer: WeakMap<CanvasRenderingContext2D, Tiles>,
  key: readonly unknown[],
  clip: { x: number; y: number; w: number; h: number },
  dx: number,
  dy: number,
  paint: (c: CanvasRenderingContext2D, x0: number, y0: number, x1: number, y1: number, ox: number) => void,
) {
  const dpr = ctx.getTransform().a;
  const k = [...key, dpr];
  let cache = layer.get(ctx);
  if (!cache) {
    cache = { key: [], tiles: new Map(), spare: [] };
    layer.set(ctx, cache);
  }
  const changed = cache.key.length !== k.length || cache.key.some((x, i) => x !== k[i]);
  if (changed) {
    cache.key = k;
    cache.spare.push(...cache.tiles.values());
    cache.tiles.clear();
  }
  if (changed) return direct(ctx, clip, dx, dy, paint);
  ctx.save();
  ctx.beginPath();
  ctx.rect(clip.x, clip.y, clip.w, clip.h);
  ctx.clip();
  // Tiles sit on whole device pixels so they join seamlessly.
  const bx = Math.round(dx * dpr);
  const by = Math.round(dy * dpr);
  const i0 = Math.floor((clip.x * dpr - bx) / TILE);
  const i1 = Math.floor(((clip.x + clip.w) * dpr - bx) / TILE);
  const j0 = Math.floor((clip.y * dpr - by) / TILE);
  const j1 = Math.floor(((clip.y + clip.h) * dpr - by) / TILE);
  for (const [id, tile] of cache.tiles) {
    const [i, j] = id.split(",").map(Number);
    if (i >= i0 && i <= i1 && j >= j0 && j <= j1) continue;
    cache.tiles.delete(id);
    cache.spare.push(tile);
  }
  cache.spare.length = Math.min(cache.spare.length, 32);
  let budget = TILES_PER_PAINT;
  const missing: [number, number][] = [];
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  for (let i = i0; i <= i1; i++) {
    for (let j = j0; j <= j1; j++) {
      let tile = cache.tiles.get(`${i},${j}`);
      if (!tile && budget > 0) {
        budget--;
        tile = cache.spare.pop() ?? document.createElement("canvas");
        if (tile.width !== TILE || tile.height !== TILE) {
          tile.width = TILE;
          tile.height = TILE;
        }
        const c = tile.getContext("2d");
        if (c) {
          c.setTransform(1, 0, 0, 1, 0, 0);
          c.clearRect(0, 0, TILE, TILE);
          c.setTransform(dpr, 0, 0, dpr, -i * TILE, -j * TILE);
          paint(c, (i * TILE) / dpr, (j * TILE) / dpr, ((i + 1) * TILE) / dpr, ((j + 1) * TILE) / dpr, bx / dpr);
        }
        cache.tiles.set(`${i},${j}`, tile);
      }
      if (tile) ctx.drawImage(tile, bx + i * TILE, by + j * TILE);
      else missing.push([i, j]);
    }
  }
  for (const [i, j] of missing) {
    const x = (bx + i * TILE) / dpr;
    const y = (by + j * TILE) / dpr;
    const t = TILE / dpr;
    ctx.save();
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.beginPath();
    ctx.rect(x, y, t, t);
    ctx.clip();
    ctx.translate(dx, dy);
    paint(ctx, x - dx, y - dy, x + t - dx, y + t - dy, dx);
    ctx.restore();
  }
  ctx.restore();
}

/** Draws a layer (see `tiled`) straight onto the canvas. */
function direct(
  ctx: CanvasRenderingContext2D,
  clip: { x: number; y: number; w: number; h: number },
  dx: number,
  dy: number,
  paint: (c: CanvasRenderingContext2D, x0: number, y0: number, x1: number, y1: number, ox: number) => void,
) {
  ctx.save();
  ctx.beginPath();
  ctx.rect(clip.x, clip.y, clip.w, clip.h);
  ctx.clip();
  ctx.translate(dx, dy);
  paint(ctx, clip.x - dx, clip.y - dy, clip.x + clip.w - dx, clip.y + clip.h - dy, dx);
  ctx.restore();
}

/** The clip's notes, in layer space: beat 0 at x = 0, the top of the top row (127) at y = 0. */
function paintNotes(ctx: CanvasRenderingContext2D, s: Scene, cx0: number, cy0: number, cx1: number, cy1: number) {
  const v = s.view;
  const top = topRow(v);
  const dw = drumW(v);
  for (const n of s.notes) {
    const y = (top - rowOfPitch(n.pitch, v)) * v.keyH;
    if (!(y + v.keyH >= cy0 && y <= cy1)) continue;
    const x0 = n.start * v.beatPx;
    const x1 = v.drums ? x0 + dw : (n.start + n.length) * v.beatPx;
    if (x1 + 2 < cx0 || x0 - 2 > cx1) continue;
    const sel = s.selected.has(n.id);
    if (v.drums) {
      // A hit: a diamond at the start, whatever the note's length.
      const [cx, cy, rx, ry] = [x0 + dw / 2, y + v.keyH / 2, dw / 2, v.keyH / 2 - 1];
      ctx.beginPath();
      ctx.moveTo(cx, cy - ry);
      ctx.lineTo(cx + rx, cy);
      ctx.lineTo(cx, cy + ry);
      ctx.lineTo(cx - rx, cy);
      ctx.closePath();
      ctx.globalAlpha = (0.45 + 0.55 * n.velocity) * (n.start >= s.clipLength ? 0.4 : 1);
      ctx.fillStyle = sel ? mix(s.color, "#ffffff", 0.45) : s.color;
      ctx.fill();
      ctx.globalAlpha = 1;
      ctx.strokeStyle = sel ? "#ffffff" : "rgba(0,0,0,0.55)";
      ctx.lineWidth = 1;
      ctx.stroke();
      continue;
    }
    const w = Math.max(2, x1 - x0 - 1);
    // Muted notes: hollow, a faint fill inside their own colour's outline.
    const muted = !!n.muted;
    ctx.globalAlpha = (muted ? 0.15 : 0.45 + 0.55 * n.velocity) * (n.start >= s.clipLength ? 0.4 : 1);
    ctx.fillStyle = sel ? mix(s.color, "#ffffff", 0.45) : s.color;
    ctx.fillRect(x0 + 0.5, y + 1, w, Math.max(2, v.keyH - 2));
    ctx.globalAlpha = 1;
    ctx.strokeStyle = sel ? "#ffffff" : muted ? s.color : "rgba(0,0,0,0.55)";
    ctx.lineWidth = 1;
    // On the lowest rows the dark outline would cover the note itself.
    if (v.keyH >= 6 || sel || muted) ctx.strokeRect(x0 + 1, y + 1.5, w - 1, Math.max(1, v.keyH - 3));
    if (w > 30 && v.keyH >= 10) {
      ctx.fillStyle = muted ? s.color : "rgba(0,0,0,0.75)";
      ctx.font = `${Math.min(10, v.keyH - 3)}px sans-serif`;
      ctx.textBaseline = "middle";
      ctx.fillText(pitchName(n.pitch), x0 + 4, y + v.keyH / 2 + 0.5);
    }
  }
}

/**
 * Velocity stems and handles, in layer space: beat 0 at x = 0, the lane's top at y = 0. Stems
 * snap to whole pixels on screen, where layer x = 0 is at `ox`.
 */
function paintVelocities(ctx: CanvasRenderingContext2D, s: Scene, cx0: number, cx1: number, ox: number) {
  const v = s.view;
  const laneTop = 6;
  const laneH = VEL_H - 10;
  const selColor = mix(s.color, "#ffffff", 0.45);
  for (const n of s.notes) {
    const x = n.start * v.beatPx;
    if (x < cx0 - 6 || x > cx1 + 1) continue;
    const h = Math.max(1, n.velocity * laneH);
    const sel = s.selected.has(n.id);
    ctx.fillStyle = sel ? selColor : s.color;
    ctx.globalAlpha = (sel ? 1 : 0.75) * (n.muted ? 0.35 : 1);
    const px = Math.round(x + ox) - ox;
    ctx.fillRect(px, laneTop + laneH - h, 1, h);
    ctx.fillRect(px - 1, laneTop + laneH - h - 1, 5, 3);
    ctx.globalAlpha = 1;
  }
}

/** Mixes two hex colours (`#rgb` / `#rrggbb`); other formats fall back to `a`. */
export function mix(a: string, b: string, t: number): string {
  const pa = parseHex(a);
  const pb = parseHex(b);
  if (!pa || !pb) return a;
  const c = pa.map((x, i) => Math.round(x + (pb[i] - x) * t));
  return `rgb(${c[0]},${c[1]},${c[2]})`;
}

function parseHex(c: string): [number, number, number] | null {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(c.trim());
  if (!m) return null;
  const h = m[1].length === 3 ? m[1].replace(/./g, (x) => x + x) : m[1];
  return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
}
