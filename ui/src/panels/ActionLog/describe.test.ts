import { describe as suite, expect, it } from "vitest";
import type { ActionEntry, DeviceInfo, Project } from "../../api/types";
import { describe, describeCommand, rows, targetOf, type Filter } from "./describe";

const project = {
  time_signature: [4, 4],
  tracks: [
    {
      id: 1,
      name: "Bass",
      instrument: { id: 7, kind: "synth.mono", name: "Mono", params: {}, data: {}, bypass: false },
      bus: { volume_db: 0, pan: 0, effects: [] },
    },
  ],
  clips: [{ id: 3, track: 1, name: "Riff", start: 0, length: 4, content: { type: "midi", notes: [] } }],
  master: { volume_db: 0, pan: 0, effects: [] },
} as unknown as Project;

const devices = [
  {
    kind: "synth.mono",
    name: "Mono",
    role: "instrument",
    category: "Synth",
    description: "",
    params: [{ id: "cutoff", name: "Cutoff", min: 20, max: 20000, default: 1000, unit: "hz", choices: [], group: "Filter" }],
  },
] as DeviceInfo[];
const ctx = { project, devices };

const entry = (seq: number, e: Partial<ActionEntry>): ActionEntry => ({
  seq,
  at_ms: 0,
  actor: { kind: "human", name: "human" },
  source: "ui",
  action: "command",
  project: "p",
  tempo_bpm: 120,
  ...e,
});

suite("action log descriptions", () => {
  it("names tracks, clips, devices and params with units", () => {
    expect(describeCommand({ type: "set_track_volume", track: 1, volume_db: -6 }, ctx)).toBe("Bass volume → -6.0 dB");
    expect(describeCommand({ type: "set_param", device: 7, param: "cutoff", value: 2400 }, ctx)).toBe("Mono Cutoff → 2.4 kHz");
    expect(describeCommand({ type: "add_notes", clip: 3, notes: [{ pitch: 60 }, { pitch: 64 }] }, ctx)).toBe("Added 2 notes to “Riff” (C4 E4)");
    expect(describeCommand({ type: "move_clip", clip: 3, start: 8, track: null }, ctx)).toBe("Moved “Riff” to bar 3");
    expect(describeCommand({ type: "add_effect", track: null, kind: "fx.unknown" }, ctx)).toBe("Added fx.unknown to Master");
    expect(describeCommand({ type: "remove_track", track: 99 }, ctx)).toBe("Removed track #99");
    expect(describeCommand({ type: "brand_new_thing" }, ctx)).toBe("Brand new thing");
  });

  it("describes undo, events and rejections", () => {
    expect(describe(entry(1, { action: "undo" }), ctx)).toBe("Undo");
    expect(describe(entry(2, { action: "event", what: "play", detail: { from_beats: 4 } }), ctx)).toBe("Played from bar 2");
    expect(describe(entry(3, { action: "rejected", command: { type: "remove_clip", clip: 3 }, error: "no such clip" }), ctx)).toBe(
      "Rejected: Removed “Riff” (no such clip)",
    );
  });

  it("folds repeats, newest first, and filters by actor", () => {
    const tweak = (seq: number, value: number, name = "human") =>
      entry(seq, {
        actor: { kind: name === "human" ? "human" : "agent", name },
        command: { type: "set_param", device: 7, param: "cutoff", value },
      });
    const all: Filter = { actor: "all", kinds: new Set(["edit", "history", "event", "rejected"]), text: "" };
    const log = [tweak(1, 100), tweak(2, 200), tweak(3, 300), tweak(4, 400, "claude")];
    const r = rows(log, ctx, all);
    expect(r.map((x) => [x.entry.seq, x.count])).toEqual([
      [4, 1],
      [3, 3],
    ]);
    expect(rows(log, ctx, { ...all, actor: "agent" }).map((x) => x.entry.seq)).toEqual([4]);
    expect(rows(log, ctx, { ...all, text: "300" }).map((x) => x.entry.seq)).toEqual([3]);
  });

  it("points at what an entry touched", () => {
    expect(targetOf(entry(1, { command: { type: "set_param", device: 7, param: "cutoff", value: 1 } }), project)).toEqual({ device: 7, track: 1 });
    expect(targetOf(entry(2, { command: { type: "resize_clip", clip: 3, length: 8 } }), project)).toEqual({ clip: 3, track: 1 });
  });
});
