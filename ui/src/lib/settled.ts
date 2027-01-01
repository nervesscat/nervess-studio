// Keys that step from what the project holds now (nudge, duplicate, fader up) need the project as
// the last edit left it. Pressed faster than the studio answers, they would all start from the same
// old value and steps would be lost, so each waits for the edit before it.

/** Edits sent whose project has not come back yet. */
let open = 0;
const waiting: (() => void)[] = [];

/** How long to wait for a project that never comes (an edit that changed nothing). */
const GIVE_UP_MS = 400;

function flush() {
  while (open === 0 && waiting.length) waiting.shift()!();
}

/** Marks an edit as under way until `landed` (or for `GIVE_UP_MS`, once it was answered). */
export async function track<T>(send: () => Promise<T>, landed: () => boolean, onChange: (check: () => void) => () => void): Promise<T> {
  open++;
  let over = false;
  const done = () => {
    if (over) return;
    over = true;
    open--;
    // After the panels have drawn the new project: their keys read it from there.
    setTimeout(flush);
  };
  try {
    const r = await send();
    if (landed()) done();
    else {
      const stop = onChange(() => landed() && end());
      const timer = setTimeout(() => end(), GIVE_UP_MS);
      const end = () => {
        stop();
        clearTimeout(timer);
        done();
      };
    }
    return r;
  } catch (e) {
    done();
    throw e;
  }
}

/** Runs `step` now, or after the edits under way. A held key's repeats are let go instead of piling up. */
export function whenSettled(step: () => void, repeat = false) {
  if (open === 0 && !waiting.length) step();
  else if (!repeat) waiting.push(step);
}
