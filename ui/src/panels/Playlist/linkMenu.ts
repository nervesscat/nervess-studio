// Linked clips in the clip menu: copies that share one pattern (`link_clips`), and making one
// unique again (`make_clip_unique`). A duplicate of a linked clip is linked too. Pure.

import type { Clip, Command } from "../../api/types";
import type { MenuEntry } from "../../overlays/ContextMenu";

/** Asks for a text (overlays/questions.ts); null when cancelled. */
export type Ask = (title: string, value: string, action: string) => Promise<string | null> | string | null;

/**
 * The commands for `n` linked copies of `clip`, end to end every `span` beats after it, as one
 * batch: the first copy gets the project's next id (commands allocate ids in order), is linked
 * with the clip, and every later copy of the now linked clip is linked too.
 */
export function duplicateLinked(clip: Clip, n: number, span: number, nextId: number): Command[] {
  const dup = (i: number): Command => ({ type: "duplicate_clip", clip: clip.id, start: clip.start + span * i, track: null });
  const cmds: Command[] = [dup(1)];
  if (clip.link === undefined) cmds.push({ type: "link_clips", clips: [clip.id, nextId] });
  for (let i = 2; i <= n; i++) cmds.push(dup(i));
  return cmds;
}

/** The menu items for linking the menu's clips, duplicating linked, or making them unique. */
export function linkItems(
  clip: Clip,
  targets: readonly Clip[],
  span: number,
  nextId: number | undefined,
  run: (...cmds: Command[]) => void,
  ask: Ask,
  /** Selects clips by id; with it, a linked clip offers "Select linked copies". */
  select?: (ids: number[]) => void,
  all: readonly Clip[] = [],
): MenuEntry[] {
  const out: MenuEntry[] = [];
  const many = targets.length > 1;
  if (!many && nextId !== undefined) {
    out.push({ label: "Duplicate linked", run: () => run(...duplicateLinked(clip, 1, span, nextId)) });
    out.push({
      label: "Duplicate linked N times…",
      run: async () => {
        const n = Number(await ask("How many linked copies?", "4", "Duplicate"));
        if (Number.isInteger(n) && n >= 1 && n <= 256) run(...duplicateLinked(clip, n, span, nextId));
      },
    });
  }
  if (many) {
    const kinds = new Set(targets.map((c) => c.content.type));
    out.push({
      label: `Link ${targets.length} clips`,
      disabled: kinds.size > 1,
      // The clicked clip's content wins: it goes first.
      run: () => run({ type: "link_clips", clips: [clip.id, ...targets.filter((c) => c.id !== clip.id).map((c) => c.id)] }),
    });
  }
  const linked = targets.filter((c) => c.link !== undefined);
  if (select && clip.link !== undefined) {
    const group = linkedCopies(all, clip);
    out.push({ label: `Select linked copies (${group.length})`, run: () => select(group) });
  }
  if (linked.length) {
    out.push({
      label: linked.length > 1 ? `Make ${linked.length} clips unique` : "Make unique",
      run: () => run(...linked.map((c): Command => ({ type: "make_clip_unique", clip: c.id }))),
    });
  }
  return out;
}

/** Every clip in `clip`'s link group, itself included, in time order (just it when unlinked). */
export function linkedCopies(all: readonly Clip[], clip: Clip): number[] {
  if (clip.link === undefined) return [clip.id];
  return all
    .filter((c) => c.link === clip.link)
    .sort((a, b) => a.start - b.start || a.track - b.track)
    .map((c) => c.id);
}
