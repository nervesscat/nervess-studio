import { useEffect, useRef } from "react";
import { onFrame } from "./ticker";
import { gainToDb, meterNorm, METER_MIN_DB } from "./scale";
import "./widgets.css";

/** Linear peak per channel (1.0 = 0 dBFS): `[l, r]` for stereo or one number for mono. */
export type MeterLevel = readonly [number, number] | number;

export interface MeterProps {
  /** The level as a prop (fine at low rates)… */
  level?: MeterLevel | null;
  /** …or read every animation frame (no React re-render at all). */
  getLevel?: () => MeterLevel | null | undefined;
  height?: number;
  /** Total width in px (default 12). */
  width?: number;
  title?: string;
}

/** dB per second the bar and the hold line fall. */
const FALL_DB_S = 24;
const HOLD_MS = 1500;
const CLIP_H = 3;

interface Channel {
  db: number;
  hold: number;
  holdAt: number;
}

function colours(el: Element) {
  const s = getComputedStyle(el);
  const v = (name: string, fallback: string) => s.getPropertyValue(name).trim() || fallback;
  return {
    bg: v("--bg", "#15171a"),
    ok: v("--ok", "#7bc47f"),
    warn: v("--accent", "#e0a030"),
    hot: v("--danger", "#d0563b"),
    text: v("--text", "#d8dce2"),
  };
}

/** A peak meter on canvas, -60..+6 dB, with peak hold and a clip light (click clears it). */
export function Meter({ level, getLevel, height = 120, width = 12, title }: MeterProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const levelRef = useRef(level);
  levelRef.current = level;
  const getRef = useRef(getLevel);
  getRef.current = getLevel;
  const clip = useRef(false);

  useEffect(() => {
    const cv = canvas.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    const dpr = window.devicePixelRatio || 1;
    cv.width = Math.round(width * dpr);
    cv.height = Math.round(height * dpr);
    const col = colours(cv);
    const chans: Channel[] = [0, 1].map(() => ({ db: -Infinity, hold: -Infinity, holdAt: 0 }));
    let last = 0;
    let drawn = "";

    return onFrame((now) => {
      const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
      last = now;
      const raw = getRef.current ? getRef.current() : levelRef.current;
      const peaks = raw == null ? [0, 0] : typeof raw === "number" ? [raw] : [raw[0], raw[1]];
      const n = peaks.length;
      for (let i = 0; i < n; i++) {
        const ch = chans[i];
        const db = gainToDb(Math.abs(peaks[i]));
        if (peaks[i] > 1) clip.current = true;
        ch.db = db >= ch.db ? db : Math.max(db, ch.db - FALL_DB_S * dt);
        if (ch.db >= ch.hold) {
          ch.hold = ch.db;
          ch.holdAt = now;
        } else if (now - ch.holdAt > HOLD_MS) {
          ch.hold = Math.max(ch.db, ch.hold - FALL_DB_S * dt);
        }
      }
      // Skip the paint when nothing visible moved.
      const key = `${n}|${chans.slice(0, n).map((c) => `${c.db.toFixed(1)},${c.hold.toFixed(1)}`).join("|")}|${clip.current}`;
      if (key === drawn) return;
      drawn = key;

      const W = cv.width;
      const H = cv.height;
      const clipH = Math.round(CLIP_H * dpr);
      const barH = H - clipH - dpr;
      const gap = n > 1 ? Math.max(1, Math.round(dpr)) : 0;
      const bw = (W - gap * (n - 1)) / n;
      ctx.fillStyle = col.bg;
      ctx.fillRect(0, 0, W, H);
      ctx.fillStyle = clip.current ? col.hot : "rgba(255,255,255,0.06)";
      ctx.fillRect(0, 0, W, clipH);
      const zone = (db: number) => H - meterNorm(db) * barH;
      for (let i = 0; i < n; i++) {
        const x = i * (bw + gap);
        const top = zone(chans[i].db);
        // Green up to -12 dB, amber to -3 dB, red above.
        const segments: [number, number, string][] = [
          [METER_MIN_DB, -12, col.ok],
          [-12, -3, col.warn],
          [-3, 6, col.hot],
        ];
        for (const [lo, hi, c] of segments) {
          const y0 = zone(hi);
          const y1 = zone(lo);
          const y = Math.max(top, y0);
          if (y < y1) {
            ctx.fillStyle = c;
            ctx.fillRect(x, y, bw, y1 - y);
          }
        }
        if (chans[i].hold > METER_MIN_DB) {
          ctx.fillStyle = chans[i].hold > 0 ? col.hot : col.text;
          ctx.fillRect(x, Math.round(zone(chans[i].hold)), bw, Math.max(1, Math.round(dpr)));
        }
      }
    });
  }, [width, height]);

  return (
    <canvas
      ref={canvas}
      className="w-meter"
      style={{ width, height }}
      title={title ?? "Peak meter (click to clear the clip light)"}
      onClick={() => {
        clip.current = false;
      }}
    />
  );
}
