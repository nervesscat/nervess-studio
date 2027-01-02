// What a log line's ids were called when it was written. The project only knows what is in it now:
// a removed clip has no name there, and an id freed by an undo goes to the next thing made, so an
// old line would take the new thing's name. The log itself says what each id was: the command that
// made it, later renames, and the name a removal took away.

import type { ActionEntry, Id } from "../../api/types";
import { RESET_EVENTS } from "../../overlays/UndoHistory/history";

/** Events that say which song file is open from there on. */
export const NAMES_SONG = new Set([...RESET_EVENTS, "project_saved"]);

/** One thing an id stood for, from the log entry `from` on. */
interface Thing {
  from: number;
  name?: string;
  /** Devices: their kind. */
  kind?: string;
}

/** An entry that loaded a project: ids start afresh there. */
interface Load {
  from: number;
  /** The file that was open until the next load; null for a song not saved. */
  song: string | null;
  /** It brought back unsaved work, so an earlier song without a file may be this one. */
  recovered?: boolean;
  /** What the song held then, by id, as far as the log speaks of it. */
  held: Record<string, { name?: string; kind?: string }>;
}

export interface Names {
  /** Per id, oldest first. */
  things: ReadonlyMap<Id, readonly Thing[]>;
  loads: readonly Load[];
}

const text = (v: unknown): string | undefined => (typeof v === "string" && v ? v : undefined);

/** Reads the names from the log (entries in any order). */
export function namesIn(entries: readonly ActionEntry[]): Names {
  const things = new Map<Id, Thing[]>();
  const loads: Load[] = [];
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
    if (e.action === "event" && NAMES_SONG.has(e.what ?? "")) {
      const d = (e.detail ?? {}) as { path?: string | null; names?: Load["held"] };
      if (RESET_EVENTS.includes(e.what ?? "")) loads.push({ from: (start = e.seq), song: d.path ?? null, held: d.names ?? {} });
      else if (loads.length) loads[loads.length - 1].song = d.path ?? null;
    }
    if (e.action === "event" && e.what === "unsaved_work_recovered" && loads.length) loads[loads.length - 1].recovered = true;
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

const loadAt = (names: Names, seq: number): Load | undefined => names.loads.filter((l) => l.from <= seq).at(-1);

/** Whether entry `seq` was written in another song than the one open now: its ids mean other things. */
export function elsewhere(names: Names | undefined, seq: number): boolean {
  const last = names?.loads.at(-1);
  if (!names || !last || last.from <= seq) return false;
  const load = loadAt(names, seq);
  // Before the first load the log was read from, there is no telling.
  return load !== undefined && (load.song === null || load.song !== last.song);
}

/** The song entry `seq` was made in, in words, when that is not the one open now; else null. */
export function otherSong(names: Names, seq: number): string | null {
  const last = names.loads.at(-1);
  const load = loadAt(names, seq);
  if (!last || !load || load === last) return null;
  if (load.song === null) return last.recovered ? null : "another song";
  return load.song === last.song ? null : load.song.split(/[\\/]/).pop()!.replace(/\.nervess$/i, "");
}

/**
 * What `id` stood for at entry `seq`, and whether it still does (then the project's own name, which
 * may have been changed since, is the better one).
 */
export function thingAt(names: Names, id: Id, seq: number): { name?: string; kind?: string; same: boolean } {
  const load = loadAt(names, seq);
  const list = names.things.get(id) ?? [];
  const i = list.filter((t) => t.from <= seq).length - 1;
  const thing = i >= 0 && list[i].from >= (load?.from ?? -Infinity) ? list[i] : undefined;
  const same = i === list.length - 1 && (names.loads.at(-1)?.from ?? -Infinity) <= seq;
  const was = thing?.name || thing?.kind ? thing : elsewhere(names, seq) ? load?.held[id] : undefined;
  return { name: was?.name, kind: was?.kind, same };
}
