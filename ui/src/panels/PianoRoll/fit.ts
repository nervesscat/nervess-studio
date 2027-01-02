// Zoom to fit: the view that shows the given notes (or the clip) whole, with a little room.

import type { Note } from "../../api/types";
import { gridBottom, KEYS_W, rowOfPitch, RULER_H, type View } from "./geometry";

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Zoom limits, as the wheel allows them (pixels per beat, pixels per row). Rows go low enough for
 * the notes of two hands to show whole in the short roll of a laptop's window. */
export const BEAT_PX = [6, 960] as const;
export const KEY_H = [3, 36] as const;
/** The lowest a row with a name on it opens with. */
const NAMED_ROW_H = 11;

/**
 * The view that frames `notes` (none: the clip's `length` and the pitches around C4): their time
 * span with a grid step's margin each side, and, unless rows are folded, their pitch range with
 * two rows of room. Width and height stay as they are; `strip` is what covers the grid's top (the
 * chord names).
 */
export function fitView(v: View, notes: readonly Note[], length: number, margin = 0.25, strip = 0): View {
  const span = notes.length
    ? [Math.min(...notes.map((n) => n.start)), Math.max(...notes.map((n) => n.start + n.length))]
    : [0, length];
  const s = Math.max(0, span[0] - margin);
  const e = Math.max(s + margin, span[1] + margin);
  const beatPx = clamp((v.width - KEYS_W - 8) / (e - s), BEAT_PX[0], BEAT_PX[1]);
  if (v.rows) return { ...v, beatPx, scrollBeat: s };
  const lo = notes.length ? Math.min(...notes.map((n) => n.pitch)) : 54;
  const hi = notes.length ? Math.max(...notes.map((n) => n.pitch)) : 66;
  const height = gridBottom(v) - RULER_H - strip;
  const rows = hi - lo + 1 + 4;
  const keyH = clamp(Math.floor(height / rows), KEY_H[0], KEY_H[1]);
  const shown = height / keyH;
  // Centre the range in the rows that fit.
  const topPitch = (lo + hi) / 2 + shown / 2 + strip / keyH;
  return { ...v, beatPx, keyH, scrollBeat: s, topPitch };
}

/**
 * The view a clip opens with: the whole `length` across, and the notes in sight, with lower rows
 * when they span more than fit at the usual height. An empty clip opens around C4, or in a folded
 * view (the drum map) at the bottom, where the kick and snare are. `strip` covers the grid's top.
 */
export function firstView(v: View, notes: readonly Note[], length: number, strip = 0): View {
  const beatPx = clamp((v.width - KEYS_W - 16) / length, 12, 240);
  const height = gridBottom(v) - RULER_H - strip;
  const used = notes.map((n) => rowOfPitch(n.pitch, v)).filter((r) => !Number.isNaN(r));
  if (!used.length) return { ...v, beatPx, topPitch: v.rows ? height / v.keyH - 1 : 60 + height / v.keyH / 2 };
  const lo = Math.min(...used);
  const hi = Math.max(...used);
  // Named rows (the drum map) stay high enough to read their names; what does not fit then is
  // cut at the top, as the kick and snare are at the bottom.
  const least = v.rows ? NAMED_ROW_H : KEY_H[0];
  const keyH = clamp(Math.floor(height / (hi - lo + 2)), Math.min(least, v.keyH), v.keyH);
  const shown = height / keyH;
  if (v.rows && shown < hi - lo + 1) return { ...v, beatPx, keyH, topPitch: lo - 1 + shown };
  return { ...v, beatPx, keyH, topPitch: (lo + hi - 1) / 2 + shown / 2 + strip / keyH };
}

/**
 * The view after `notes` moved by `dp` semitones and `dt` beats (keys, a typed pitch or start): the
 * side they move towards stays in sight when it was, scrolled no further than that takes.
 */
export function followMove(v: View, notes: readonly Note[], dp: number, dt: number, strip = 0): View {
  const rows = (n: Note, d: number) => rowOfPitch(n.pitch + d, v);
  const cover = strip / v.keyH;
  const shown = (gridBottom(v) - RULER_H) / v.keyH;
  const across = (v.width - KEYS_W) / v.beatPx;
  let { topPitch, scrollBeat } = v;
  if (dp > 0) {
    const was = Math.max(...notes.map((n) => rows(n, 0)));
    const now = Math.max(...notes.map((n) => rows(n, dp)));
    if (topPitch - was >= cover && topPitch - now < cover) topPitch = now + cover + 1;
  } else if (dp < 0) {
    const was = Math.min(...notes.map((n) => rows(n, 0)));
    const now = Math.min(...notes.map((n) => rows(n, dp)));
    if (topPitch - was + 1 <= shown && topPitch - now + 1 > shown) topPitch = now + shown - 2;
  }
  if (dt > 0) {
    const was = Math.max(...notes.map((n) => n.start + n.length));
    if (was <= scrollBeat + across && was + dt > scrollBeat + across) scrollBeat = was + dt + 8 / v.beatPx - across;
  } else if (dt < 0) {
    const was = Math.min(...notes.map((n) => n.start));
    if (was >= scrollBeat && was + dt < scrollBeat) scrollBeat = was + dt - 8 / v.beatPx;
  }
  return { ...v, topPitch: Number.isNaN(topPitch) ? v.topPitch : topPitch, scrollBeat: Math.max(0, scrollBeat) };
}
