// The warp marker strip over the clip editor's waveform: each marker a flag at its beat with
// the tempo the sample plays at up to the next. Double-click to pin the sound there, drag to
// move (snapped; Alt: free; Shift: slide the sound under it), right-click to remove. A drag
// is one command on pointer-up.

import { useLayoutEffect, useRef, useState } from "react";
import type { Clip, Command, WarpMarker } from "../../api/types";
import { segmentBpms } from "../../lib/warp";
import { beatToX, type View } from "./geometry";
import { addCommands, dragMarkers, hitMarker, moveCommand } from "./warp";

export const STRIP_H = 16;

export interface WarpStripProps {
  clip: Clip;
  markers: readonly WarpMarker[];
  enabled: boolean;
  bpm: number;
  view: View;
  /** Snap grid in beats. */
  grid: number;
  /** The beat the grid is counted from: where the meter at the clip starts. */
  gridFrom: number;
  color: string;
  /** The markers a drag shows (null when none is under way), so the waveform can follow it. */
  onPreview: (markers: WarpMarker[] | null) => void;
  run: (...commands: Command[]) => Promise<unknown>;
}

interface Drag {
  marker: WarpMarker;
  x: number;
  slip: boolean;
  moved: boolean;
}

export function WarpStrip(p: WarpStripProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const drag = useRef<Drag | null>(null);
  const [shown, setShown] = useState<readonly WarpMarker[] | null>(null);
  const markers = shown ?? p.markers;

  useLayoutEffect(() => {
    const cv = canvas.current;
    if (!cv || p.view.width === 0) return;
    const dpr = window.devicePixelRatio || 1;
    cv.width = Math.round(p.view.width * dpr);
    cv.height = Math.round(STRIP_H * dpr);
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const css = getComputedStyle(cv);
    const tok = (n: string, f: string) => css.getPropertyValue(n).trim() || f;
    ctx.fillStyle = tok("--panel-2", "#23272d");
    ctx.fillRect(0, 0, p.view.width, STRIP_H);
    const flag = tok("--marker", "#c9c36a");
    const hot = tok("--accent", "#e0a030");
    ctx.font = "10px sans-serif";
    ctx.textBaseline = "middle";
    ctx.globalAlpha = p.enabled ? 1 : 0.4;
    const bpms = segmentBpms(markers);
    markers.forEach((m, i) => {
      const x = Math.round(beatToX(m.beat, p.view)) + 0.5;
      ctx.fillStyle = m.id === drag.current?.marker.id ? hot : flag;
      ctx.beginPath();
      ctx.moveTo(x - 5, 1);
      ctx.lineTo(x + 5, 1);
      ctx.lineTo(x, STRIP_H - 2);
      ctx.closePath();
      ctx.fill();
      const bpm = bpms[i];
      if (bpm !== null) {
        ctx.fillStyle = tok("--muted", "#8a919c");
        ctx.fillText(bpm.toFixed(1), x + 7, STRIP_H / 2);
      }
    });
    ctx.globalAlpha = 1;
  });

  const localX = (e: { clientX: number }) => e.clientX - canvas.current!.getBoundingClientRect().left;
  const preview = (ms: WarpMarker[] | null) => {
    setShown(ms);
    p.onPreview(ms);
  };
  const dragged = (d: Drag, x: number, free: boolean) =>
    dragMarkers(p.clip, p.bpm, p.markers, d.marker.id, d.x, x, p.view, p.grid, { from: p.gridFrom, slip: d.slip, free });

  return (
    <canvas
      ref={canvas}
      className="ac-warp-strip"
      data-hint="Double-click: add · Drag: move (Alt: off the grid, Shift: slide) · Right-click: remove"
      style={{ height: STRIP_H, width: "100%", display: "block", touchAction: "none" }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        const x = localX(e);
        const m = hitMarker(p.markers, x, p.view);
        if (!m) return;
        canvas.current!.setPointerCapture(e.pointerId);
        drag.current = { marker: m, x, slip: e.shiftKey, moved: false };
      }}
      onPointerMove={(e) => {
        const x = localX(e);
        const d = drag.current;
        canvas.current!.style.cursor = d || hitMarker(p.markers, x, p.view) ? "ew-resize" : "copy";
        if (!d || (!d.moved && Math.abs(x - d.x) < 3)) return;
        d.moved = true;
        preview(dragged(d, x, e.altKey));
      }}
      onPointerUp={(e) => {
        const d = drag.current;
        drag.current = null;
        if (!d?.moved) return;
        const after = dragged(d, localX(e), e.altKey).find((m) => m.id === d.marker.id);
        if (!after) return preview(null);
        void p.run(moveCommand(p.clip, d.marker, after, d.slip)).finally(() => preview(null));
      }}
      onPointerCancel={() => {
        drag.current = null;
        preview(null);
      }}
      onDoubleClick={(e) => {
        const x = localX(e);
        if (hitMarker(p.markers, x, p.view)) return;
        const cmds = addCommands(p.clip, p.bpm, x, p.view);
        if (cmds) void p.run(...cmds);
      }}
      onContextMenu={(e) => {
        const m = hitMarker(p.markers, localX(e), p.view);
        if (!m) return;
        e.preventDefault();
        void p.run({ type: "remove_warp_marker", clip: p.clip.id, marker: m.id });
      }}
    />
  );
}
