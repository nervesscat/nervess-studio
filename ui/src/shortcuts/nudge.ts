// Transport maths behind the global keys (tempo nudge, bar steps, song end). Pure.

export const TEMPO_MIN = 20;
export const TEMPO_MAX = 999;

/** The tempo `delta` BPM away, kept in range and to one decimal (the tempo field's step). */
export function nudgeTempo(bpm: number, delta: number): number {
  const t = Math.round((bpm + delta) * 10) / 10;
  return Math.min(TEMPO_MAX, Math.max(TEMPO_MIN, t));
}

/** Where the song ends: the last clip end, or the loop end if that is later. */
export function songEndBeat(clips: readonly { start: number; length: number }[], loop: [number, number] | null | undefined): number {
  let end = loop ? loop[1] : 0;
  for (const c of clips) end = Math.max(end, c.start + c.length);
  return end;
}
