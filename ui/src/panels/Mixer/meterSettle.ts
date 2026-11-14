// When a mixer meter has nothing left to paint: a level under the scale's floor is all one
// picture, so a level still falling there (towards -inf) must not keep the frame loop busy.

/** The value a level is compared and keyed by: at the scale's floor or above it, the floor. */
export function floorDb(db: number, min: number): number {
  return Math.max(min, db);
}

/** Whether every bar and line of a meter is under its scale (nothing visible is left to move). */
export function underScale(levels: readonly number[], min: number): boolean {
  return levels.every((db) => db <= min);
}
