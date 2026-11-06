// One requestAnimationFrame loop shared by every animated widget (meters), so twenty meters
// cost one frame callback instead of twenty, and nothing re-renders React at 30-60 Hz.

type Tick = (now: number) => void;

const ticks = new Set<Tick>();
let frame = 0;

function loop(now: number) {
  for (const t of ticks) t(now);
  frame = ticks.size ? requestAnimationFrame(loop) : 0;
}

/** Calls `tick` every animation frame until the returned function is called. */
export function onFrame(tick: Tick): () => void {
  ticks.add(tick);
  if (!frame && typeof requestAnimationFrame !== "undefined") frame = requestAnimationFrame(loop);
  return () => {
    ticks.delete(tick);
  };
}
