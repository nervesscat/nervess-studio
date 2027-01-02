// What the page keeps beside the song by the ids in it (A/B slots, the last loop, a kit's open pad)
// means other things in another song: it is dropped when one opens.

const drops = new Set<() => void>();

/** Registers what to drop. */
export function onAnotherSong(drop: () => void): void {
  drops.add(drop);
}

/** Another song has opened. */
export function dropSongState(): void {
  for (const drop of drops) drop();
}
