import { useEffect, useRef, useState } from "react";
import { browserApi } from "../../api/browser";
import type { BrowserThumb } from "../../api/types";

const BUCKETS = 48;
const cache = new Map<string, Promise<BrowserThumb | null>>();

/** A thumbnail's data, fetched once per file and modification time. */
function thumbOf(path: string, modified: number): Promise<BrowserThumb | null> {
  const key = `${path}\u0000${modified}`;
  let p = cache.get(key);
  if (!p) {
    p = browserApi.thumb(path, BUCKETS).catch(() => null);
    if (cache.size > 2000) cache.clear();
    cache.set(key, p);
  }
  return p;
}

/** A row's small waveform, drawn once it scrolls into view. */
export function Thumb({ path, modified, progress }: { path: string; modified: number; progress?: number | null }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [visible, setVisible] = useState(typeof IntersectionObserver === "undefined");
  const [data, setData] = useState<BrowserThumb | null>(null);

  useEffect(() => {
    const c = ref.current;
    if (!c || visible) return;
    const io = new IntersectionObserver((es) => {
      if (es.some((e) => e.isIntersecting)) {
        setVisible(true);
        io.disconnect();
      }
    });
    io.observe(c);
    return () => io.disconnect();
  }, [visible]);

  useEffect(() => {
    if (!visible) return;
    let live = true;
    void thumbOf(path, modified).then((t) => live && setData(t));
    return () => {
      live = false;
    };
  }, [visible, path, modified]);

  useEffect(() => {
    const c = ref.current;
    const ctx = c?.getContext?.("2d");
    if (!c || !ctx || !data) return;
    const dpr = window.devicePixelRatio || 1;
    const w = c.clientWidth || 48;
    const h = c.clientHeight || 14;
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    const css = getComputedStyle(c);
    const n = data.max.length;
    const mid = h / 2;
    const bw = w / n;
    for (let i = 0; i < n; i++) {
      const played = progress != null && i / n < progress;
      ctx.fillStyle = played ? css.getPropertyValue("--accent") || "#e8a33d" : css.getPropertyValue("--muted") || "#888";
      const top = mid - data.max[i] * mid;
      const bottom = mid - data.min[i] * mid;
      ctx.fillRect(i * bw, top, Math.max(1, bw - 0.5), Math.max(1, bottom - top));
    }
  }, [data, progress]);

  return <canvas ref={ref} className="sb-thumb" aria-hidden />;
}
