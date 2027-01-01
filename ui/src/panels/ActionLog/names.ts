// What a log line's ids were called when it was written. The project only knows what is in it now:
// a removed clip has no name there, and an id freed by an undo goes to the next thing made, so an
// old line would take the new thing's name. The log itself says what each id was: the command that
// made it, later renames, and the name a removal took away.

import type { ActionEntry, Id } from "../../api/types";
import { RESET_EVENTS } from "../../overlays/UndoHistory/history";

/** One thing an id stood for, from the log entry `from` on. */
interface Thing {
  from: number;
  name?: string;
  /** Devices: their kind. */
  kind?: string;
}

export interface Names {
  /** Per id, oldest first. */
  things: ReadonlyMap<Id, readonly Thing[]>;
  /** The entries that loaded a project: ids start afresh there. */
  loads: readonly number[];
}

const text = (v: unknown): string | undefined => (typeof v === "string" && v ? v : undefined);

/** Reads the names from the log (entries in any order). */
export function namesIn(entries: readonly ActionEntry[]): Names {
  const things = new Map<Id, Thing[]>();
  const loads: number[] = [];
  let start = -Infinity;
  /** What the id stands for now, if the log has said since the project was loaded. */
  const now = (id: unknown): Thing | undefined => {
    const last = things.get(id as Id)?.at(-1);
    return last && last.from >= start ? last : undefined;
  };
  const add = (id: Id | undefined, thing: Thing) => {
    if (id === undefined) return;
    const list = things.get(id);
    if (list?.at(-1)?.from === thing.from) list[list.length - 1] = thing;
    else if (list) list.push(thing);
    else things.set(id, [thing]);
  };
  for (const e of [...entries].sort((a, b) => a.seq - b.seq)) {
    if (e.action === "event" && RESET_EVENTS.includes(e.what ?? "")) loads.push((start = e.seq));
    const c = e.command as Record<string, unknown> | undefined;
    if (e.action !== "command" || !c) continue;
    const made = e.outcome?.created?.[0];
    // An id the log knew, handed out again after an undo (to a recording, a note): what it was called
    // before stays with the lines before.
    for (const id of e.outcome?.created ?? []) if (things.has(id)) add(id, { from: e.seq });
    switch (c.type) {
      case "add_track":
      case "add_midi_clip":
      case "add_audio_clip":
        add(made, { from: e.seq, name: text(c.name) });
        break;
      case "set_instrument":
      case "add_effect":
        add(made, { from: e.seq, name: text(c.name), kind: text(c.kind) });
        break;
      case "duplicate_clip":
      case "split_clip":
        add(made, { from: e.seq, name: now(c.clip)?.name });
        break;
      case "rename_track":
      case "rename_clip": {
        const thing = now(c.type === "rename_track" ? c.track : c.clip);
        if (thing) thing.name = text(c.name);
        break;
      }
      case "remove_track":
      case "remove_clip":
      case "remove_device": {
        const id = (c.track ?? c.clip ?? c.device) as Id;
        const name = text(e.outcome?.removed);
        const thing = now(id);
        if (thing) thing.name = name ?? thing.name;
        else if (name) add(id, { from: start, name });
        break;
      }
    }
  }
  return { things, loads };
}

/**
 * What `id` stood for at entry `seq`, and whether it still does (then the project's own name, which
 * may have been changed since, is the better one).
 */
export function thingAt(names: Names, id: Id, seq: number): { name?: string; kind?: string; same: boolean } {
  const load = names.loads.filter((s) => s <= seq).at(-1) ?? -Infinity;
  const list = names.things.get(id) ?? [];
  const i = list.filter((t) => t.from <= seq).length - 1;
  const thing = i >= 0 && list[i].from >= load ? list[i] : undefined;
  const same = i === list.length - 1 && (names.loads.at(-1) ?? -Infinity) <= seq;
  return { name: thing?.name, kind: thing?.kind, same };
}
