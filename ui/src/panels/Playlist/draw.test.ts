import { beforeAll, describe, expect, it } from "vitest";
import type { Clip, Note, Track } from "../../api/types";
import { darkInkOn, drawLanes, shade, stickyX, type LanesScene } from "./draw";

beforeAll(() => {
  // draw.ts reads its palette from the document's CSS tokens.
  const g = globalThis as Record<string, unknown>;
  g.document ??= { documentElement: { dataset: {} } };
  g.getComputedStyle ??= () => ({ getPropertyValue: () => "" });
});

/** A canvas context that only counts the rectangles filled. */
function fakeCtx(width: number, height: number) {
  const rects: { x: number; y: number; w: number; h: number; style: unknown }[] = [];
  const noop = () => {};
  const t: Record<string, unknown> = { canvas: { width, height } };
  t.fillRect = (x: number, y: number, w: number, h: number) => rects.push({ x, y, w, h, style: t.fillStyle });
  const ctx = new Proxy(
    t,
    {
      get: (t, k) => (k in t ? t[k as string] : noop),
      set: (t, k, v) => ((t[k as string] = v), true),
    },
  );
  return { ctx: ctx as unknown as CanvasRenderingContext2D, rects };
}

const NOTE = shade("#4ea1d3", 0.45);

const track: Track = {
  id: 1,
  name: "Lead",
  kind: "instrument",
  color: "#4ea1d3",
  instrument: null,
  bus: { volume_db: 0, pan: 0, effects: [] } as unknown as Track["bus"],
  mute: false,
  solo: false,
  armed: false,
};

function scene(notes: Note[], pxPerBeat: number, length: number): LanesScene {
  const clip: Clip = { id: 9, track: 1, name: "Dense", start: 0, length, content: { type: "midi", notes } };
  return {
    width: 1000,
    height: 200,
    view: { pxPerBeat, scrollX: 0, scrollY: 0, trackH: 80 },
    sig: [4, 4] as unknown as LanesScene["sig"],
    bpm: 120,
    tracks: [track],
    clips: [{ clip, start: 0, length, row: 0 }],
    selected: new Set(),
    selectedTrack: null,
    loop: null,
    marquee: null,
  };
}

/** Sixteenth notes over `beats` beats, cycling through 12 pitches. */
function dense(beats: number): Note[] {
  return Array.from({ length: beats * 4 }, (_, i) => ({
    id: i + 1,
    pitch: 60 + (i % 12),
    start: i / 4,
    length: 0.25,
    velocity: 0.8,
  }));
}

describe("playlist clip previews", () => {
  it("zoomed out, overlapping one-pixel notes are painted once per cell", () => {
    const notes = dense(1024); // 4096 notes in a clip 64 px wide
    const { ctx, rects } = fakeCtx(1000, 200);
    drawLanes(ctx, scene(notes, 0.0625, 1024));
    const noteRects = rects.filter((r) => r.style === NOTE);
    // At most one rect per pixel column and pitch row, instead of one per note.
    expect(noteRects.length).toBeGreaterThan(0);
    expect(noteRects.length).toBeLessThanOrEqual(65 * 12);
    expect(noteRects.length).toBeLessThan(notes.length / 4);
    // Every pitch row still shows up, and the whole clip is covered.
    expect(new Set(noteRects.map((r) => Math.round(r.y))).size).toBe(12);
    expect(Math.max(...noteRects.map((r) => r.x))).toBeGreaterThan(60);
  });

  it("zoomed in, every note is painted", () => {
    const notes = dense(16); // 64 notes over 16 beats at 40 px per beat
    const { ctx, rects } = fakeCtx(1000, 200);
    drawLanes(ctx, scene(notes, 40, 16));
    expect(rects.filter((r) => r.style === NOTE).length).toBe(64);
  });

  it("a drum hit is a mark where it falls, however long its note", () => {
    const { ctx, rects } = fakeCtx(1000, 200);
    const s = scene([0, 1, 2, 3].map((b) => ({ id: b, pitch: 36, start: b, length: 1, velocity: 0.8 })), 40, 4);
    const kit = { ...track, instrument: { kind: "synth.drums" } as Track["instrument"] };
    drawLanes(ctx, { ...s, tracks: [kit] });
    expect(rects.filter((r) => r.style === NOTE).map((r) => r.w)).toEqual([3, 3, 3, 3]);
  });

  it("shade is stable across calls", () => {
    expect(shade("#4ea1d3", 0.45)).toBe(shade("#4ea1d3", 0.45));
    expect(["#d0c97a", "#e0a030", "#7bc47f"].map(darkInkOn)).toEqual([true, true, true]);
    expect(["#d0563b", "#4ea1d3", "#b07cd8"].map(darkInkOn)).toEqual([false, false, false]);
    expect(shade("#fff", -0.5)).toBe("rgb(128, 128, 128)");
    expect(shade("nope", 0.2)).toBe("nope");
  });
});

describe("a clip's name", () => {
  it("stays at the edge of the view while the clip is in it", () => {
    expect(stickyX({ x: -300, w: 800 }, 4, 50)).toBe(4);
    // The clip's last stretch pushes it out; a clip shorter than its name keeps it at its start.
    expect(stickyX({ x: -300, w: 330 }, 4, 50)).toBe(-24);
    expect(stickyX({ x: -10, w: 40 }, 4, 50)).toBe(-6);
  });
});
