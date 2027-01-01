import { describe, expect, it } from "vitest";
import type { ActionEntry, Command, DeviceInfo, Project } from "../../api/types";
import { rows, type Filter } from "./describe";
import { namesIn } from "./names";

const all: Filter = { actor: "all", kinds: new Set(["edit", "history", "event", "rejected"]), text: "" };
const line = (seq: number, e: Partial<ActionEntry>): ActionEntry => ({
  seq,
  at_ms: 0,
  actor: { kind: "human", name: "human" },
  source: "ui",
  action: "command",
  project: "p",
  tempo_bpm: 120,
  ...e,
});
const did = (seq: number, command: Command, created: number[] = [], removed?: string) => line(seq, { command, outcome: { created, removed } });
const device = (id: number, name: string) => ({ id, name, kind: `fx.${name.toLowerCase()}`, params: {}, data: {}, bypass: false });
const song = (effects: unknown[], clips: unknown[] = []) =>
  ({ time_signature: [4, 4], tracks: [], clips, master: { volume_db: 0, pan: 0, effects } }) as unknown as Project;
const lines = (entries: ActionEntry[], project: Project) => rows(entries, { project, devices: [], names: namesIn(entries) }, all).map((r) => r.line).reverse();

describe("names in the log", () => {
  it("keeps the name of a clip that was removed, in every line about it", () => {
    const entries = [did(1, { type: "set_notes", clip: 3, notes: [] }), did(2, { type: "remove_clip", clip: 3 }, [], "Riff")];
    expect(lines(entries, song([]))).toEqual(["Replaced the notes of “Riff” (0 notes)", "Removed “Riff”"]);
  });

  it("does not give a device the name of the one that got its id after an undo", () => {
    const params = { a: 1, b: 2 };
    const entries = [
      did(1, { type: "add_effect", track: null, kind: "fx.rotary", name: "Rotary" }, [48]),
      did(2, { type: "set_params", device: 48, params }),
      line(3, { action: "undo" }),
      did(4, { type: "add_effect", track: null, kind: "fx.glue", name: "Glue" }, [48]),
      did(5, { type: "set_params", device: 48, params }),
    ];
    const out = lines(entries, song([device(48, "Glue")]));
    expect(out[1]).toBe("Rotary: set 2 parameters");
    expect(out[4]).toBe("Glue: set 2 parameters");
  });

  it("uses the project's name for what is still there, and no number for what it cannot name", () => {
    const entries = [did(1, { type: "add_midi_clip", track: 1, start: 0, length: 4, name: "Pattern" }, [3]), did(2, { type: "set_notes", clip: 3, notes: [] })];
    expect(lines(entries, song([], [{ id: 3, track: 1, name: "Intro", start: 0, length: 4 }]))[1]).toContain("“Intro”");
    expect(lines([did(1, { type: "set_bypass", device: 9, bypass: true })], song([]))[0]).toBe("Bypassed a device");
  });

  it("a removed effect that carried its kind as its name reads as the device it is", () => {
    const entries = [did(1, { type: "add_effect", track: 1, kind: "fx.ms20", name: null }, [9]), did(2, { type: "remove_device", device: 9 }, [], "fx.ms20")];
    const devices = [{ kind: "fx.ms20", name: "MS-20 Filter", params: [] } as unknown as DeviceInfo];
    const said = rows(entries, { project: song([]), devices, names: namesIn(entries) }, all).map((r) => r.line);
    expect(said[0]).toBe("Removed MS-20 Filter");
  });

  it("a line keeps its name when a recording got the id later", () => {
    const entries = [
      did(1, { type: "add_midi_clip", track: 1, start: 0, length: 4, name: "Hook" }, [5]),
      did(2, { type: "duplicate_clip", clip: 5, start: 4 }, [6]),
      // Both undone; then a recording is given the same id.
      did(5, { type: "record_take" } as unknown as Command, [5]),
    ];
    const said = lines(entries, song([], [{ id: 5, name: "Recording", track: 1, start: 0, length: 4 }]));
    expect(said[1]).toContain("“Hook”");
  });
});
