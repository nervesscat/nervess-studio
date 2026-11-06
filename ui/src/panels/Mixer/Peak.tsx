import { useEffect, useRef } from "react";
import { meters } from "../../api/client";
import type { Id } from "../../api/types";
import { onFrame, wakeFrames } from "../../components";
import { levelFrom, peakText } from "./helpers";

/** The loudest peak since the last reset (click), updated per frame without re-rendering. */
export function Peak({ meterKey, resetToken }: { meterKey: Id | "master"; resetToken: number }) {
  const el = useRef<HTMLButtonElement>(null);
  const peak = useRef(0);

  useEffect(() => {
    peak.current = 0;
    wakeFrames();
  }, [resetToken]);

  useEffect(() => {
    let shown = "";
    return onFrame(() => {
      const l = levelFrom(meters.latest, meters.at, performance.now(), meterKey);
      if (l) peak.current = Math.max(peak.current, l[0], l[1]);
      const text = peakText(peak.current);
      if (text !== shown && el.current) {
        shown = text;
        el.current.textContent = text;
        el.current.classList.toggle("is-hot", peak.current >= 1);
      }
      // Only new meter frames change it, and every one wakes the loop.
      return false;
    });
  }, [meterKey]);

  return (
    <button
      ref={el}
      className="mx-peak"
      title="Peak since reset (click to reset)"
      onClick={(e) => {
        e.stopPropagation();
        peak.current = 0;
        wakeFrames();
      }}
    >
      -inf
    </button>
  );
}
