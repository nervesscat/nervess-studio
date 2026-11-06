// The song overview under the playlist: the whole arrangement squeezed into one strip, with the
// visible part as a box to drag. Pure maths, no DOM.

/** The strip's scale: beats ↔ x over the whole song. */
export interface OverviewScale {
  /** Strip width, px. */
  width: number;
  /** Beats the strip spans (the song plus room after it). */
  beats: number;
}

export const ovX = (beat: number, s: OverviewScale) => (s.beats > 0 ? (beat / s.beats) * s.width : 0);
export const ovBeat = (x: number, s: OverviewScale) => (s.width > 0 ? (x / s.width) * s.beats : 0);

/** The box of the visible part of the playlist, px in the strip (at least 6 px wide). */
export function viewportBox(scrollX: number, viewW: number, pxPerBeat: number, s: OverviewScale): { x: number; w: number } {
  const x = ovX(scrollX / pxPerBeat, s);
  const w = Math.max(6, ovX(viewW / pxPerBeat, s));
  return { x: Math.min(x, Math.max(0, s.width - w)), w };
}

/**
 * The playlist scroll for a press at `x` in the strip: inside the box it grabs the box where it
 * was pressed (`grab` = offset into it); outside it centres the box there.
 */
export function scrollForPress(x: number, box: { x: number; w: number }, s: OverviewScale, pxPerBeat: number): { scrollX: number; grab: number } {
  const inside = x >= box.x && x <= box.x + box.w;
  const grab = inside ? x - box.x : box.w / 2;
  return { scrollX: ovBeat(x - grab, s) * pxPerBeat, grab };
}

/** The scroll while dragging with the box grabbed `grab` px from its left edge. */
export const scrollForDrag = (x: number, grab: number, s: OverviewScale, pxPerBeat: number) => ovBeat(x - grab, s) * pxPerBeat;

/** Lanes the strip packs the tracks into (each at least 2 px tall). */
export const overviewLanes = (tracks: number, height: number) => Math.max(1, Math.min(tracks, Math.floor(height / 2)));
