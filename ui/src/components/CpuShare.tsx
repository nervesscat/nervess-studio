import { useEffect, useRef } from "react";
import { meters } from "../api/client";
import { cpuShareBand, cpuShareText, liveCpu, type CpuScope } from "./cpuShare";
import { onFrame } from "./ticker";

/** Readouts change at most this often, so the digits stay readable. */
const REDRAW_MS = 250;

/**
 * A small "3.1%" readout of what a device or track costs the audio thread, from the meter
 * stream (share of the block's deadline). Blank while nothing plays. Drawn off React.
 */
export function CpuShare({ scope, className }: { scope: CpuScope; className?: string }) {
  const el = useRef<HTMLSpanElement>(null);
  const key = "device" in scope ? `d${scope.device}` : `t${scope.track}`;
  const current = useRef(scope);
  current.current = scope;
  useEffect(() => {
    let last = -Infinity;
    let drawn = "";
    return onFrame((now) => {
      if (now - last < REDRAW_MS) return drawn === "" && meters.at < last ? false : undefined;
      last = now;
      const share = liveCpu(meters.latest, meters.at, now, current.current);
      const text = cpuShareText(share);
      if (text === drawn || !el.current) return drawn === "" ? false : undefined;
      drawn = text;
      el.current.textContent = text;
      el.current.dataset.band = cpuShareBand(share);
    }, el.current);
  }, [key]);
  return <span ref={el} className={`w-cpu${className ? ` ${className}` : ""}`} title="CPU: share of the audio deadline this takes (while playing)" />;
}
