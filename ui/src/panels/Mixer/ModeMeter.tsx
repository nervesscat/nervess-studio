import { useEffect, useRef } from "react";
import type { StereoLevel } from "../../api/types";
import { gainToDb, onFrame, wakeFrames } from "../../components";
import { MODE_CLIP_H, meterRange, meterShows, modeNorm, modeZones, smoothRms, type MeterMode, type Zone } from "./meterModes";
import { floorDb, underScale } from "./meterSettle";
import "../../components/widgets.css";

export interface ModeMeterProps {
  mode: MeterMode;
  /** Linear peak per channel, read every animation frame. */
  getPeak: () => StereoLevel | null | undefined;
  /** Linear RMS per channel, read every animation frame (RMS and K modes). */
  getRms: () => StereoLevel | null | undefined;
  height: number;
  /** Total width in px. */
  width: number;
  /** Changing it clears the clip light (the mixer's "Reset peaks"). */
  resetToken?: number;
}

/** dB per second the bar and the hold line fall. */
const FALL_DB_S = 24;
const HOLD_MS = 1500;

interface Channel {
  peak: number;
  rms: number;
  hold: number;
  holdAt: number;
}

function colours(el: Element): Record<Zone | "bg" | "text" | "line", string> {
  const s = getComputedStyle(el);
  const v = (name: string, fallback: string) => s.getPropertyValue(name).trim() || fallback;
  return {
    bg: v("--bg", "#15171a"),
    ok: v("--ok", "#7bc47f"),
    warn: v("--accent", "#e0a030"),
    hot: v("--danger", "#d0563b"),
    text: v("--text", "#d8dce2"),
    line: v("--accent-2", "#4ea1d3"),
  };
}

const MODE_TITLE: Record<MeterMode, string> = {
  peak: "Peak meter",
  rms: "RMS meter",
  "peak-rms": "RMS meter with peak line",
  k20: "K-20 meter (0 = -20 dBFS)",
  k14: "K-14 meter (0 = -14 dBFS)",
  k12: "K-12 meter (0 = -12 dBFS)",
};

/**
 * A channel strip's meter on canvas in one of the console modes: peak, RMS, peak+RMS or a
 * K-scale. Keeps a peak-hold line, and a clip light that latches on any sample over full scale
 * until clicked (or the peaks are reset).
 */
export function ModeMeter({ mode, getPeak, getRms, height, width, resetToken }: ModeMeterProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const peakRef = useRef(getPeak);
  peakRef.current = getPeak;
  const rmsRef = useRef(getRms);
  rmsRef.current = getRms;
  const clip = useRef(false);

  useEffect(() => {
    clip.current = false;
  }, [resetToken]);

  useEffect(() => {
    const cv = canvas.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    const dpr = window.devicePixelRatio || 1;
    cv.width = Math.round(width * dpr);
    cv.height = Math.round(height * dpr);
    const col = colours(cv);
    const shows = meterShows(mode);
    const { min } = meterRange(mode);
    const zones = modeZones(mode);
    const chans: Channel[] = [0, 1].map(() => ({ peak: -Infinity, rms: 0, hold: -Infinity, holdAt: 0 }));
    let last = 0;
    let drawn = "";

    return onFrame((now) => {
      const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
      last = now;
      const peaks = peakRef.current() ?? [0, 0];
      const rmss = rmsRef.current() ?? [0, 0];
      for (let i = 0; i < 2; i++) {
        const ch = chans[i];
        const p = Math.abs(peaks[i]);
        if (p > 1) clip.current = true;
        const db = gainToDb(p);
        ch.peak = db >= ch.peak ? db : Math.max(db, ch.peak - FALL_DB_S * dt);
        ch.rms = smoothRms(ch.rms, Math.abs(rmss[i]), dt);
        if (ch.peak >= ch.hold) {
          ch.hold = ch.peak;
          ch.holdAt = now;
        } else if (now - ch.holdAt > HOLD_MS) {
          ch.hold = Math.max(ch.peak, ch.hold - FALL_DB_S * dt);
        }
      }
      const bars = chans.map((c) => (shows.bar === "peak" ? c.peak : gainToDb(c.rms)));
      // Skip the paint when nothing visible moved. Under the scale is all one: a level still
      // falling there (towards -inf) changes no pixel.
      const at = (db: number) => floorDb(db, min).toFixed(1);
      const key = `${chans.map((c, i) => `${at(bars[i])},${at(c.peak)},${at(c.hold)}`).join("|")}|${clip.current}`;
      if (key === drawn) {
        // Settled once every bar and line is under the scale: the next meter frame wakes it.
        return underScale(chans.flatMap((c, i) => [bars[i], c.peak, c.hold]), min) ? false : undefined;
      }
      drawn = key;

      const W = cv.width;
      const H = cv.height;
      const clipH = Math.round(MODE_CLIP_H * dpr);
      const top = clipH + dpr;
      const barH = H - top;
      const gap = Math.max(1, Math.round(dpr));
      const bw = (W - gap) / 2;
      const line = Math.max(1, Math.round(dpr));
      const y = (db: number) => top + (1 - modeNorm(mode, db)) * barH;
      ctx.fillStyle = col.bg;
      ctx.fillRect(0, 0, W, H);
      ctx.fillStyle = clip.current ? col.hot : "rgba(255,255,255,0.06)";
      ctx.fillRect(0, 0, W, clipH);
      for (let i = 0; i < 2; i++) {
        const x = i * (bw + gap);
        const barTop = y(bars[i]);
        for (const z of zones) {
          const y0 = Math.max(barTop, y(z.hi));
          const y1 = y(z.lo);
          if (y0 < y1) {
            ctx.fillStyle = col[z.zone];
            ctx.fillRect(x, y0, bw, y1 - y0);
          }
        }
        const c = chans[i];
        if (shows.peakLine && c.peak > min) {
          ctx.fillStyle = col.line;
          ctx.fillRect(x, Math.round(y(c.peak)), bw, line);
        }
        if (c.hold > min) {
          ctx.fillStyle = c.hold > 0 ? col.hot : col.text;
          ctx.fillRect(x, Math.round(y(c.hold)), bw, line);
        }
      }
    }, cv);
  }, [mode, width, height]);

  return (
    <canvas
      ref={canvas}
      className="w-meter"
      data-testid="mixer-meter"
      data-mode={mode}
      style={{ width, height }}
      title={`${MODE_TITLE[mode]} (click to clear the clip light)`}
      onClick={(e) => {
        e.stopPropagation();
        clip.current = false;
        wakeFrames();
      }}
    />
  );
}
