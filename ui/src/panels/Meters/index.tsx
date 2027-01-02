import { useEffect, useRef, useState } from "react";
import { api, meters, setSpectrumViewed } from "../../api/client";
import { SPECTRUM_BANDS_HZ } from "../../api/types";
import { onFrame, wakeFrames } from "../../components";
import {
  bandLabel,
  correlationPos,
  dbPos,
  emptyHold,
  fall,
  fmtBalance,
  fmtCorrelation,
  fmtLevel,
  fmtLufs,
  fmtWidth,
  holdPeaks,
  LABELLED_BANDS,
  labelledTicks,
  LEVEL_TICKS,
  LOUDNESS_SLOTS,
  readMaster,
  sinceReset,
  SPECTRUM_MAX_DB,
  SPECTRUM_MIN_DB,
  spectrumHeights,
  toDb,
  type ClipHold,
  type MasterReading,
} from "./helpers";
import "./meters.css";

/** The latest master reading, for widgets that poll every animation frame. */
const latest = (): MasterReading | null => readMaster(meters.latest, meters.at, performance.now());

function colours(el: Element) {
  const s = getComputedStyle(el);
  const v = (name: string, fallback: string) => s.getPropertyValue(name).trim() || fallback;
  return {
    bg: v("--lcd-bg", "#0b0d0f"),
    line: v("--lcd-line", "#2e333b"),
    dim: v("--lcd-dim", "#8a919c"),
    text: v("--lcd-text", "#f1f3f6"),
    low: v("--meter-low", "#4fbf6a"),
    mid: v("--meter-mid", "#e3b341"),
    high: v("--meter-high", "#e0533b"),
    accent: v("--accent-2", "#4ea1d3"),
  };
}

/** How long the master's canvases keep animating (falling bars) after the meter stream stops. */
const SETTLE_AFTER_MS = 4000;

/** A canvas sized to its box (in device pixels), redrawn by `paint` each frame it asks to. */
function useCanvas(paint: (ctx: CanvasRenderingContext2D, w: number, h: number, dpr: number, now: number, col: ReturnType<typeof colours>) => void) {
  const ref = useRef<HTMLCanvasElement>(null);
  const paintRef = useRef(paint);
  paintRef.current = paint;
  useEffect(() => {
    const cv = ref.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    let col = colours(cv);
    let size = "";
    let quietSince = performance.now();
    // A resize while the loop is settled (the studio stopped) has no frame to notice it.
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => wakeFrames());
    ro?.observe(cv);
    const off = onFrame((now) => {
      const dpr = window.devicePixelRatio || 1;
      const w = Math.max(1, Math.round(cv.clientWidth * dpr));
      const h = Math.max(1, Math.round(cv.clientHeight * dpr));
      const key = `${w}x${h}`;
      if (key !== size) {
        size = key;
        cv.width = w;
        cv.height = h;
        col = colours(cv);
      }
      paintRef.current(ctx, w, h, dpr, now, col);
      // With no meter stream (stopped, silent) the bars still fall for a while, then the canvas
      // settles until the next meter frame wakes the loop.
      if (latest()) quietSince = now;
      return now - quietSince < SETTLE_AFTER_MS ? undefined : false;
    }, cv);
    return () => {
      ro?.disconnect();
      off();
    };
  }, []);
  return ref;
}

/** Peak (thin, bright) and RMS (wide, dim) bars for L and R with a dB scale between them. */
function LevelBars({ hold, onClip }: { hold: ClipHold; onClip: (peak: [number, number]) => void }) {
  const state = useRef({ peak: [-Infinity, -Infinity], rms: [-Infinity, -Infinity], last: 0 });
  const holdRef = useRef(hold);
  holdRef.current = hold;
  const onClipRef = useRef(onClip);
  onClipRef.current = onClip;
  const ref = useCanvas((ctx, w, h, dpr, now, col) => {
    const s = state.current;
    const dt = s.last ? Math.min(0.1, (now - s.last) / 1000) : 0;
    s.last = now;
    const m = latest();
    if (m) onClipRef.current(m.peak);
    for (let ch = 0; ch < 2; ch++) {
      s.peak[ch] = fall(s.peak[ch], toDb(m?.peak[ch] ?? 0), dt);
      s.rms[ch] = fall(s.rms[ch], toDb(m?.rms?.[ch] ?? 0), dt);
    }
    ctx.fillStyle = col.bg;
    ctx.fillRect(0, 0, w, h);
    const pad = Math.round(4 * dpr);
    const scaleW = Math.round(26 * dpr);
    const barW = Math.floor((w - scaleW - pad * 2) / 2);
    const top = pad;
    const bottom = h - pad;
    const y = (db: number) => bottom - dbPos(db) * (bottom - top);
    // Scale in the middle.
    ctx.font = `${Math.round(9 * dpr)}px ui-monospace, monospace`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    const named = labelledTicks(bottom - top, 9 * dpr);
    for (const t of LEVEL_TICKS) {
      const ty = Math.round(y(t)) + 0.5;
      ctx.fillStyle = col.line;
      ctx.fillRect(pad, ty, barW, 1);
      ctx.fillRect(pad + barW + scaleW, ty, barW, 1);
      ctx.fillStyle = t === 0 ? col.mid : col.dim;
      if (named.includes(t)) ctx.fillText(t > 0 ? `+${t}` : String(t), pad + barW + scaleW / 2, ty);
    }
    const zones: [number, number, string][] = [
      [-60, -12, col.low],
      [-12, -3, col.mid],
      [-3, 6, col.high],
    ];
    for (let ch = 0; ch < 2; ch++) {
      const x = pad + ch * (barW + scaleW);
      const rmsTop = y(s.rms[ch]);
      const pkTop = y(s.peak[ch]);
      for (const [lo, hi, c] of zones) {
        const y0 = y(hi);
        const y1 = y(lo);
        // RMS: the full bar width, dimmed.
        const yr = Math.max(rmsTop, y0);
        if (yr < y1) {
          ctx.globalAlpha = 0.85;
          ctx.fillStyle = c;
          ctx.fillRect(x, yr, barW, y1 - yr);
        }
        // Peak: a narrower bar over it, translucent above the RMS.
        const yp = Math.max(pkTop, y0);
        const yEnd = Math.min(y1, rmsTop);
        if (yp < yEnd) {
          ctx.globalAlpha = 0.35;
          ctx.fillStyle = c;
          ctx.fillRect(x + barW * 0.2, yp, barW * 0.6, yEnd - yp);
        }
        ctx.globalAlpha = 1;
      }
      // Peak line and the held maximum.
      if (Number.isFinite(s.peak[ch]) && s.peak[ch] > -60) {
        ctx.fillStyle = col.text;
        ctx.fillRect(x, Math.round(pkTop), barW, Math.max(1, Math.round(dpr)));
      }
      const held = toDb(holdRef.current.max[ch]);
      if (held > -60) {
        ctx.fillStyle = held > 0 ? col.high : col.accent;
        ctx.fillRect(x, Math.round(y(held)), barW, Math.max(1, Math.round(dpr * 2)));
      }
    }
  });
  return <canvas ref={ref} className="mt-levels" title="Master peak (line, narrow bar) and RMS (wide bar), dBFS" />;
}

/** Correlation from -1 (out of phase) to +1 (mono); 0 is unrelated, wide stereo. Also on the mixer's master section. */
export function Correlation() {
  const smooth = useRef(0.5);
  const ref = useCanvas((ctx, w, h, dpr, _now, col) => {
    const a = latest()?.analysis;
    const target = correlationPos(a ? a.correlation : null);
    smooth.current += (target - smooth.current) * 0.3;
    ctx.fillStyle = col.bg;
    ctx.fillRect(0, 0, w, h);
    const mid = Math.round(w / 2);
    ctx.fillStyle = col.line;
    for (const p of [0, 0.25, 0.5, 0.75, 1]) ctx.fillRect(Math.min(w - 1, Math.round(p * w)), 0, 1, h);
    const x = Math.round(smooth.current * w);
    ctx.fillStyle = smooth.current < 0.5 ? col.high : smooth.current < 0.6 ? col.mid : col.low;
    ctx.fillRect(Math.min(x, mid), Math.round(h * 0.25), Math.abs(x - mid), Math.round(h * 0.5));
    ctx.fillStyle = col.text;
    ctx.fillRect(Math.min(w - 2 * dpr, Math.max(0, x - dpr)), 0, Math.round(2 * dpr), h);
  });
  return <canvas ref={ref} className="mt-corr" title="Stereo correlation: -1 out of phase, 0 wide, +1 mono" />;
}

/** One bar per third-octave band of the master. */
function Spectrum() {
  const bars = useRef<number[]>([]);
  const last = useRef(0);
  // The studio analyses the spectrum only while it is on screen (in the lighter profiles).
  useEffect(() => {
    setSpectrumViewed(true);
    return () => setSpectrumViewed(false);
  }, []);
  const ref = useCanvas((ctx, w, h, dpr, now, col) => {
    const n = SPECTRUM_BANDS_HZ.length;
    const heights = spectrumHeights(latest()?.analysis?.bands, n);
    const range = SPECTRUM_MAX_DB - SPECTRUM_MIN_DB;
    // 24 dB a second, as the level bars fall, however many frames that is.
    const step = (24 * (last.current ? Math.min(0.1, (now - last.current) / 1000) : 0)) / range;
    last.current = now;
    bars.current = heights.map((t, i) => Math.max(t, (bars.current[i] ?? 0) - step));
    ctx.fillStyle = col.bg;
    ctx.fillRect(0, 0, w, h);
    const labelH = Math.round(11 * dpr);
    const plotH = h - labelH;
    ctx.fillStyle = col.line;
    for (let db = SPECTRUM_MAX_DB; db >= SPECTRUM_MIN_DB; db -= 12) {
      ctx.fillRect(0, Math.round(plotH * ((SPECTRUM_MAX_DB - db) / range)) + 0.5, w, 1);
    }
    const slot = w / n;
    const gap = Math.max(1, Math.round(dpr));
    ctx.font = `${Math.round(8.5 * dpr)}px ui-monospace, monospace`;
    ctx.textAlign = "center";
    ctx.textBaseline = "bottom";
    for (let i = 0; i < n; i++) {
      const x = Math.round(i * slot);
      const bw = Math.max(1, Math.round((i + 1) * slot) - x - gap);
      const bh = Math.round(bars.current[i] * plotH);
      ctx.fillStyle = col.accent;
      ctx.fillRect(x, plotH - bh, bw, bh);
      const hz = SPECTRUM_BANDS_HZ[i];
      if (LABELLED_BANDS.has(hz)) {
        ctx.fillStyle = col.dim;
        ctx.fillText(bandLabel(hz), x + bw / 2, h);
      }
    }
  });
  return <canvas ref={ref} className="mt-spectrum" title={`Master spectrum, third-octave bands, ${SPECTRUM_MIN_DB}..${SPECTRUM_MAX_DB} dB`} />;
}

/** Text readouts updated per frame by writing to the DOM directly (no React re-render). */
export function useReadouts(fill: (m: MasterReading | null) => Record<string, string>) {
  const root = useRef<HTMLDivElement>(null);
  const fillRef = useRef(fill);
  fillRef.current = fill;
  useEffect(() => {
    const shown: Record<string, string> = {};
    return onFrame(() => {
      const el = root.current;
      if (!el) return;
      const m = latest();
      const values = fillRef.current(m);
      for (const [k, v] of Object.entries(values)) {
        if (shown[k] === v) continue;
        shown[k] = v;
        const node = el.querySelector<HTMLElement>(`[data-k="${k}"]`);
        if (node) node.textContent = v;
      }
      // Only meter frames change the readouts, and every one wakes the loop.
      return m ? undefined : false;
    }, root.current);
  }, []);
  return root;
}

/** The master's meters: levels, clip hold, correlation, spectrum and loudness. */
export function Meters() {
  const [hold, setHold] = useState<ClipHold>(emptyHold);
  const holdRef = useRef(hold);
  holdRef.current = hold;
  const onPeak = (peak: [number, number]) => {
    const next = holdPeaks(holdRef.current, peak);
    if (next !== holdRef.current) {
      holdRef.current = next;
      setHold(next);
    }
  };
  const reset = () => {
    holdRef.current = emptyHold();
    setHold(holdRef.current);
    // The held line is drawn by a frame, which a settled loop does not run until something wakes it.
    wakeFrames();
  };

  const readouts = useReadouts((m) => {
    const a = m?.analysis;
    const out: Record<string, string> = {
      pkL: fmtLevel(m ? m.peak[0] : null),
      pkR: fmtLevel(m ? m.peak[1] : null),
      rmsL: fmtLevel(m?.rms ? m.rms[0] : null),
      rmsR: fmtLevel(m?.rms ? m.rms[1] : null),
      corr: fmtCorrelation(a?.correlation),
      bal: fmtBalance(a?.balance),
      width: fmtWidth(a?.width),
    };
    // Integrated and true peak are read after the song has stopped: they stay until the reset.
    const heard = { ...m?.loudness, ...sinceReset(m, meters.loudness) };
    for (const s of LOUDNESS_SLOTS) out[s.key] = fmtLufs(heard[s.key]);
    return out;
  });

  const clipped = hold.clipped[0] || hold.clipped[1];

  return (
    <div className="panel meters" ref={readouts}>
      <div className="mt-head">
        <span className="mt-title">Master</span>
        <span className="mt-fill" />
        <button className={`mt-clip${clipped ? " is-hot" : ""}`} title="Highest peak since reset; red once over 0 dBFS (click to reset)" onClick={reset}>
          {clipped ? "CLIP " : ""}
          {fmtLevel(Math.max(hold.max[0], hold.max[1]))}
        </button>
      </div>
      <div className="mt-body">
        <div className="mt-col mt-level-col">
          <LevelBars hold={hold} onClip={onPeak} />
          <div className="mt-lr">
            <span>L</span>
            <span>R</span>
          </div>
          <table className="mt-table">
            <tbody>
              <tr>
                <th>Peak</th>
                <td data-k="pkL">—</td>
                <td data-k="pkR">—</td>
              </tr>
              <tr>
                <th>RMS</th>
                <td data-k="rmsL">—</td>
                <td data-k="rmsR">—</td>
              </tr>
              <tr>
                <th>Hold</th>
                <td className={hold.clipped[0] ? "is-hot" : ""}>{fmtLevel(hold.max[0])}</td>
                <td className={hold.clipped[1] ? "is-hot" : ""}>{fmtLevel(hold.max[1])}</td>
              </tr>
            </tbody>
          </table>
        </div>
        <div className="mt-col mt-main-col">
          <div className="mt-section">
            <div className="mt-label">
              Loudness{" "}
              <button
                className="mt-loud-reset"
                title="Start the integrated loudness, range and true peak afresh"
                onClick={() => void api.resetLoudness().catch(() => undefined)}
              >
                Reset
              </button>
            </div>
            <div className="mt-loud">
              {LOUDNESS_SLOTS.map((s) => (
                <div key={s.key} className="mt-loud-cell" title={s.title}>
                  <span className="mt-loud-k">{s.label}</span>
                  <span className="mt-loud-v" data-k={s.key}>
                    —
                  </span>
                  <span className="mt-loud-u">{s.unit}</span>
                </div>
              ))}
            </div>
          </div>
          <div className="mt-section">
            <div className="mt-label">
              <span>Correlation</span>
              <span className="mt-val" data-k="corr">
                —
              </span>
            </div>
            <Correlation />
            <div className="mt-scale">
              <span>-1</span>
              <span>0</span>
              <span>+1</span>
            </div>
            <div className="mt-pair">
              <span>
                Balance <b data-k="bal">—</b>
              </span>
              <span>
                Width <b data-k="width">—</b>
              </span>
            </div>
          </div>
          <div className="mt-section mt-grow">
            <div className="mt-label">Spectrum</div>
            <Spectrum />
          </div>
        </div>
      </div>
    </div>
  );
}
