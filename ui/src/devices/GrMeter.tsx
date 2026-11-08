import { useEffect, useRef } from "react";
import { meters } from "../api/client";
import type { Id, MeterFrame } from "../api/types";
import { onFrame } from "../components";

/** A frame older than this is silence (the studio stops sending once nothing sounds). */
const STALE_MS = 300;
/** The bar's full scale. */
export const GR_FULL_DB = 24;
/** dB a second the bar falls back by (it rises at once, like a VU's needle on a hit). */
const FALL_DB_S = 30;

/** An effect's live gain reduction (dB, ≥ 0) in the latest meter frame; 0 when stale or absent. */
export function liveReduction(frame: MeterFrame | null, at: number, now: number, device: Id): number {
  if (!frame || now - at > STALE_MS) return 0;
  const db = frame.reduction?.[String(device)] ?? 0;
  return Number.isFinite(db) && db > 0 ? db : 0;
}

/**
 * The effect's gain reduction as the studio measures it, from the meter stream: a bar that
 * grows leftwards from 0 dB and a readout. Drawn off React (one shared animation frame).
 */
export function GrMeter({ device }: { device: Id }) {
  const bar = useRef<HTMLSpanElement>(null);
  const text = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    let shown = 0;
    let last = 0;
    let drawn = "";
    return onFrame((now) => {
      const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
      last = now;
      const db = liveReduction(meters.latest, meters.at, now, device);
      shown = db >= shown ? db : Math.max(db, shown - FALL_DB_S * dt);
      const key = shown.toFixed(1);
      if (key === drawn) return shown === 0 ? false : undefined;
      drawn = key;
      if (bar.current) bar.current.style.width = `${Math.min(shown / GR_FULL_DB, 1) * 100}%`;
      if (text.current) text.current.textContent = shown >= 0.05 ? `-${key}` : "0.0";
    }, bar.current);
  }, [device]);
  return (
    <div className="dv-gr-row dv-gr-live" title="Gain reduction now (while the studio plays)">
      <span className="dv-gr-in">now</span>
      <span className="dv-gr-bar">
        <span ref={bar} style={{ width: "0%" }} />
      </span>
      <span className="dv-gr-val" ref={text}>0.0</span>
    </div>
  );
}
