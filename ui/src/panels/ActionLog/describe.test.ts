import { describe as suite, expect, it } from "vitest";
import type { ActionEntry, DeviceInfo, Project } from "../../api/types";
import { describe, describeCommand, describeStep, rows, stats, targetOf, type Filter } from "./describe";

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
const all: Filter = { actor: "all", kinds: new Set(["edit", "history", "event", "rejected"]), text: "" };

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
  it("keeps events about different things apart", () => {
    const ev = (seq: number, what: string, detail: unknown) => entry(seq, { action: "event", what, detail });
    const counts = (log: ActionEntry[]) => rows(log, ctx, all).map((r) => r.count);
    expect(counts([ev(1, "agent_request", { text: "Darker bass" }), ev(2, "agent_request", { text: "Add claps" })])).toEqual([1, 1]);
    expect(counts([ev(1, "project_open", { demo: "a" }), ev(2, "project_loaded", { path: null }), ev(3, "project_open", { demo: "b" })])).toEqual([1, 1]);
    expect(counts([ev(1, "preset_load", { device: 7, preset: "A" }), ev(2, "preset_load", { device: 8, preset: "B" })])).toEqual([1, 1]);
    // Trying presets on one device, and sounds in the browser, stays one line.
    expect(counts([ev(1, "preset_load", { device: 7, preset: "A" }), ev(2, "preset_load", { device: 7, preset: "B" })])).toEqual([2]);
    expect(counts([ev(1, "sample_preview", { sample: "a" }), ev(2, "sample_preview", { sample: "b" })])).toEqual([2]);
  });

  it("tells one opening of a song once", () => {
    const ev = (seq: number, what: string, detail: unknown, at_ms = seq) => entry(seq, { action: "event", what, detail, at_ms });
    const log = [
      ev(1, "project_loaded", { path: null }),
      ev(2, "project_new", {}),
      ev(3, "project_loaded", { path: null }),
      ev(4, "template_new", { template: "House", genre: "House" }),
      ev(5, "template_new", { template: "House" }),
      ev(6, "project_loaded", { path: null }),
      ev(7, "project_open", { demo: "neon", name: "Neon Drive" }),
      ev(8, "project_loaded", { path: "/songs/mine.nervess" }),
    ];
    expect(rows(log, ctx, all).map((r) => `${r.line} ${r.count}`)).toEqual([
      "Opened “mine.nervess” 1",
      "Opened demo “Neon Drive” 1",
      "New from template “House” 1",
      "Started an empty project 1",
    ]);
  });

  it("shows a solo or a loop once, not as the edit and as what was listened to", () => {
    const log = [
      entry(1, { command: { type: "set_track_solo", track: 1, solo: true } }),
      entry(2, { action: "event", what: "solo_listen", detail: { track: 1 } }),
      entry(3, { action: "event", what: "loop", detail: { enabled: true }, at_ms: 9000 }),
    ];
    expect(rows(log, ctx, all).map((r) => r.line)).toEqual(["Loop on (listening)", "Soloed Bass"]);
    const loop = (seq: number, region: [number, number] | null) => entry(seq, { command: { type: "set_loop_region", region } });
    expect(rows([loop(1, [0, 4]), loop(2, [0, 8]), loop(3, null)], ctx, all).map((r) => r.line)).toEqual(["Loop off", "Loop bar 1 → bar 3"]);
    // Asked for the events alone, it is there.
    expect(rows(log, ctx, { ...all, kinds: new Set(["event"]) }).map((r) => r.line)).toContain("Soloed Bass to listen");
  });

  it("names a VCA and a mixer scene, and a pan law as the mixer does", () => {
    const mix = { project: { ...project, vcas: [{ id: 20, name: "Rhythm" }], scenes: [{ id: 30, name: "Verse mix" }] } as unknown as Project, devices };
    expect(describeCommand({ type: "set_vca_volume", vca: 20, volume_db: -3 }, mix)).toBe("Rhythm volume → -3.0 dB");
    expect(describeCommand({ type: "recall_mixer_scene", scene: 30 }, mix)).toBe("Recalled mixer scene “Verse mix”");
    expect(describeCommand({ type: "set_pan_law", law: "minus3" }, mix)).toBe("Pan law → -3 dB");
    expect(describe(entry(1, { command: { type: "set_vca_volume", vca: 9, volume_db: 0 } }), mix)).toBe("A VCA volume → 0.0 dB");
  });

  it("counts bars through the meter changes, as the ruler does", () => {
    const waltz = { project: { ...project, meter_changes: [{ beat: 12, numerator: 3, denominator: 4 }] } as Project, devices };
    expect(describeCommand({ type: "move_clip", clip: 3, start: 24, track: null }, waltz)).toBe("Moved “Riff” to bar 8");
    expect(describeCommand({ type: "add_midi_clip", track: 1, start: 18, length: 3, name: null }, waltz)).toBe("Added a MIDI clip on Bass at bar 6 (1 bar)");
    expect(describe(entry(1, { action: "event", what: "stop", detail: { beats: 15.538 } }), waltz)).toBe("Stopped at bar 5");
  });

  it("a recording says what was recorded: notes, a take, or how many takes", () => {
    const rec = (mode: string, ...takes: number[]) =>
      describeCommand({ type: "record_midi", track: 1, start: 0, length: 4, mode, takes: takes.map((n) => Array(n).fill({ pitch: 60 })) } as never, ctx);
    expect(rec("overdub", 4)).toBe("Recorded 4 notes on Bass at bar 1");
    expect(rec("takes", 4)).toBe("Recorded a take on Bass at bar 1 (4 notes)");
    expect(rec("takes", 4, 3, 1)).toBe("Recorded 3 takes on Bass at bar 1");
    expect(rec("replace", 2)).toBe("Recorded over Bass at bar 1 (2 notes)");
  });

  it("names tracks, clips, devices and params with units", () => {
    expect(describeCommand({ type: "set_track_volume", track: 1, volume_db: -6 }, ctx)).toBe("Bass volume → -6.0 dB");
    expect(describeCommand({ type: "set_param", device: 7, param: "cutoff", value: 2400 }, ctx)).toBe("Mono Cutoff → 2.4 kHz");
    expect(describeCommand({ type: "add_notes", clip: 3, notes: [{ pitch: 60 }, { pitch: 64 }] }, ctx)).toBe("Added 2 notes to “Riff” (C4 E4)");
    expect(describeCommand({ type: "move_clip", clip: 3, start: 8, track: null }, ctx)).toBe("Moved “Riff” to bar 3");
    expect(describeCommand({ type: "add_effect", track: null, kind: "fx.unknown" }, ctx)).toBe("Added fx.unknown to Master");
    expect(
      describeCommand({ type: "link_soundbank", link: { id: "x", name: "Xylophone", format: "sfz", file: "x.sfz", licence_id: "CC0-1.0" } }, ctx),
    ).toBe("Linked the soundbank “Xylophone”");
    expect(describeCommand({ type: "unlink_soundbank", id: "x" }, ctx)).toBe("Unlinked the soundbank “x”");
    expect(describeCommand({ type: "remove_track", track: 99 }, ctx)).toBe("Removed a track");
    expect(describeCommand({ type: "brand_new_thing" }, ctx)).toBe("Brand new thing");
  });

  it("says what was put on a device, not the key it is stored under", () => {
    const data = (key: string, value: string) => describeCommand({ type: "set_device_data", device: 7, key, value }, ctx);
    expect(data("zone.s041", "60 48 96 /s/Kick 01-85ba00eea5af0028.wav")).toBe("Mapped “Kick 01” on Mono");
    expect(data("pad.3", "/k/Snare.wav")).toBe("Put “Snare” on pad 3 of Mono");
    expect(data("pad.3", "")).toBe("Cleared pad 3 of Mono");
    expect(data("kit", "/kits/909")).toBe("Loaded the kit “909” on Mono");
    expect(data("plugin_state", "UwAAAAAAAOA/AAAAAAAAAAA=")).toBe("Changed inside Mono");
    expect(describe(entry(1, { action: "event", what: "profile", detail: { from: "balanced", to: "low_latency" } }), ctx)).toBe("Performance → Low latency");
  });

  it("describes clip and time edits in words", () => {
    expect(describeCommand({ type: "transform_notes", clip: 3, notes: [], transform: { op: "transpose", semitones: 12 } }, ctx)).toBe(
      "Transposed the notes of “Riff” by 12 semitones",
    );
    expect(describeCommand({ type: "join_clips", clips: [3, 4] }, ctx)).toBe("Joined 2 clips");
    expect(describeCommand({ type: "clear_range", start: 0, end: 4, tracks: [1, 2] }, ctx)).toMatch(/^Cleared .* on 2 tracks$/);
    expect(describeCommand({ type: "remove_range", start: 0, end: 4, tracks: [1] }, ctx)).toMatch(/^Ripple-deleted .* on 1 track$/);
    expect(describeCommand({ type: "copy_range", start: 0, end: 4, tracks: [1], to: 8 }, ctx)).toMatch(/^Copied .* of 1 track to /);
    expect(describeCommand({ type: "link_clips", clips: [3, 4, 5] }, ctx)).toBe("Linked 3 clips");
    expect(describeCommand({ type: "make_clip_unique", clip: 3 }, ctx)).toBe("Made “Riff” unique");
    expect(describeCommand({ type: "split_clip", clip: 3, at: 2 }, ctx)).toMatch(/^Split “Riff” at /);
  });
  it("describes undo, events and rejections", () => {
    expect(describe(entry(1, { action: "undo" }), ctx)).toBe("Undo");
    expect(describe(entry(2, { action: "event", what: "play", detail: { from_beats: 4 } }), ctx)).toBe("Played from bar 2");
    const looped = { position_beats: 4, loop_region: [4, 12] };
    expect(describe(entry(4, { action: "event", what: "play", detail: looped }), ctx)).toBe("Played from bar 2, looping bar 2 to bar 4");
    expect(describe(entry(5, { action: "event", what: "play", detail: { position_beats: 0, loop_region: null } }), ctx)).toBe("Played from bar 1");
    expect(describe(entry(6, { action: "event", what: "metronome", detail: { enabled: false } }), ctx)).toBe("Metronome off");
    const macro = (detail: unknown) => describe(entry(7, { action: "event", what: "macro", detail }), ctx);
    expect(macro({ device: 7, kind: "synth.mono", adjective: "brighter", amount: 1 })).toBe("Made Mono brighter");
    expect(macro({ device: 7, adjective: "more_space", amount: 0.5 })).toBe("Made Mono more space (half a step)");
    expect(macro({ track: 1, adjective: "a bit warmer and wider", amount: 1 })).toMatch(/^Made .*Bass.* a bit warmer and wider$/);
    expect(macro({ device: 7, adjective: "brighter", to: 0.7 })).toBe("Set Mono to 70% brighter");
    expect(macro({ adjective: "dirtier", phrase: "much dirtier", amount: 2, kinds: ["synth.mono"] })).toBe("Made Mono much dirtier");
    expect(describe(entry(3, { action: "rejected", command: { type: "remove_clip", clip: 3 }, error: "no clip 3" }), ctx)).toBe(
      "Rejected: Removed “Riff” (That clip is not in the song any more)",
    );
  });

  it("says what an export wrote", () => {
    const line = (detail: object) => describe(entry(1, { action: "event", what: "render", detail: detail as never }), ctx);
    expect(line({ kind: "export_sections", path: "/b/Neon Drive sections" })).toBe("Exported the sections to “Neon Drive sections”");
    expect(line({ kind: "export_mix", path: "/b/Neon Drive.wav" })).toBe("Exported the mix to “Neon Drive.wav”");
    expect(line({ seconds: 4 })).toBe("Rendered 4 s of the mix");
  });

  it("one step on many notes, clips or tracks is one row", () => {
    const step = (from: number, ...commands: object[]) => commands.map((command, j) => entry(from + j, { command: command as never, joins: j > 0 }));
    const up = (from: number) => step(from, ...[60, 62, 64].map((pitch, n) => ({ type: "update_note", clip: 3, note: n, pitch })));
    const log = [...up(1), ...up(4), ...step(7, { type: "remove_clip", clip: 8 }, { type: "remove_clip", clip: 9 }), ...step(9, { type: "remove_clip", clip: 3 })];
    const r = rows(log, ctx, all);
    expect(r.map((x) => [x.line, x.count, x.entries.length])).toEqual([
      ["Removed “Riff”", 1, 1],
      ["Removed 2 clips", 1, 2],
      ["Edited 3 notes in “Riff”: pitch", 2, 6],
    ]);
    expect(r[2].oldest.seq).toBe(1);
    // The taste view asks for a step by its first entry.
    const mixed = [...log, ...step(10, { type: "remove_clip", clip: 3 }, { type: "set_tempo", bpm: 90 }, { type: "set_tempo", bpm: 91 })];
    expect(describeStep(mixed, 7, 2, ctx)).toBe("Removed 2 clips");
    expect(describeStep(mixed, 9, 1, ctx)).toBe("Removed “Riff”");
    expect(describeStep(mixed, 10, 3, ctx)).toBe("Removed “Riff” + 2 more");
    expect(describeStep(mixed, 99, 1, ctx)).toBeNull();
    // Slicing is one clip cut many times; a split at the playhead cuts several clips once.
    const cut = (...at: [number, number][]) => rows(step(1, ...at.map(([clip, beat]) => ({ type: "split_clip", clip, at: beat }))), ctx, all)[0].line;
    expect(cut([3, 1], [20, 2], [21, 3])).toBe("Cut “Riff” into 4 pieces");
    expect(cut([3, 2], [4, 2])).toBe("Split 2 clips");
  });

  it("folds repeats, newest first, and filters by actor", () => {
    const tweak = (seq: number, value: number, name = "human") =>
      entry(seq, {
        actor: { kind: name === "human" ? "human" : "agent", name },
        command: { type: "set_param", device: 7, param: "cutoff", value },
      });
    const log = [tweak(1, 100), tweak(2, 200), tweak(3, 300), tweak(4, 400, "claude")];
    const r = rows(log, ctx, all);
    expect(r.map((x) => [x.entry.seq, x.count])).toEqual([
      [4, 1],
      [3, 3],
    ]);
    expect(rows(log, ctx, { ...all, actor: "agent" }).map((x) => x.entry.seq)).toEqual([4]);
    expect(rows(log, ctx, { ...all, text: "300" }).map((x) => x.entry.seq)).toEqual([3]);
    // Different effects added to one track are different actions, not one repeated.
    const add = (seq: number, kind: string) => entry(seq, { command: { type: "add_effect", track: 1, kind, name: null, index: null } });
    expect(rows([add(5, "fx.chorus"), add(6, "fx.delay"), add(7, "fx.delay")], ctx, all).map((x) => x.count)).toEqual([2, 1]);
  });

  it("points at what an entry touched", () => {
    expect(targetOf(entry(1, { command: { type: "set_param", device: 7, param: "cutoff", value: 1 } }), project)).toEqual({ device: 7, track: 1 });
    expect(targetOf(entry(2, { command: { type: "resize_clip", clip: 3, length: 8 } }), project)).toEqual({ clip: 3, track: 1 });
  });
});

suite("taste signals", () => {
  it("counts edits by actor and agent edits the human undid", () => {
    const cmd = (seq: number, name: string): ActionEntry =>
      entry(seq, { actor: { kind: name === "human" ? "human" : "agent", name }, command: { type: "set_tempo", bpm: 120 } });
    const log = [cmd(1, "human"), cmd(2, "claude"), entry(3, { action: "undo" }), cmd(4, "claude"), cmd(5, "human"), entry(6, { action: "undo" })];
    expect(stats(log)).toEqual({ edits: { human: 2, claude: 2 }, undoneAgent: 1, events: 0 });
    // A batch (same ms) undoes as one step, counted once however often it is undone and redone.
    const batch = (seq: number): ActionEntry => ({ ...cmd(seq, "claude"), at_ms: 500 });
    const log2 = [cmd(1, "human"), batch(2), batch(3), entry(4, { action: "undo" }), entry(5, { action: "redo" }), entry(6, { action: "undo" }), entry(7, { action: "undo" })];
    expect(stats(log2)).toEqual({ edits: { human: 1, claude: 2 }, undoneAgent: 1, events: 0 });
    expect(describe(entry(7, { action: "event", what: "play", detail: { position_beats: 8 } }), ctx)).toBe("Played from bar 3");
  });
});

suite("log privacy events", () => {
  const ev = (what: string, detail: unknown = null) => describe(entry(1, { action: "event", what, detail }), ctx);
  it("reads pausing, resuming and forgetting, ignoring the project snapshot", () => {
    expect(ev("logging_paused")).toBe("Paused logging");
    expect(ev("logging_resumed")).toBe("Resumed logging");
    expect(ev("log_forgotten", { entries: 12, since_ms: 0, until_ms: 5, project: { tracks: [] } })).toBe("Forgot 12 actions");
    expect(ev("log_forgotten", { entries: 1 })).toBe("Forgot 1 action");
  });
});

suite("agent verdicts", () => {
  const ev = (what: string, detail: unknown = null) => describe(entry(1, { action: "event", what, detail }), ctx);
  it("reads the agent panel's accept and reject", () => {
    expect(ev("agent_accepted", { agent: "claude", edits: 3 })).toBe("Accepted claude's 3 edits");
    expect(ev("agent_rejected", { agent: "claude", edits: 1 })).toBe("Rejected claude's 1 edit");
    expect(ev("agent_rejected")).toBe("Rejected an agent's edits");
  });
});

suite("automation, markers and samples in words", () => {
  const withLane = { ...project, markers: [{ id: 5, beat: 8, name: "Verse", color: null }], automation: [{ id: 9, enabled: true, points: [], target: { type: "track_volume", track: 1 } }] } as unknown as Project;
  const c = { project: withLane, devices };
  it("says what was automated, grouped, sent and moved", () => {
    const say = (cmd: object) => describeCommand(cmd as Parameters<typeof describeCommand>[0], c);
    expect(say({ type: "add_automation_lane", target: { type: "track_pan", track: 1 } })).toBe("Automated Bass pan");
    expect(say({ type: "add_automation_lane", target: { type: "device_param", device: 7, param: "cutoff" } })).toBe("Automated Mono Cutoff");
    expect(say({ type: "add_automation_point", lane: 9, point: { beat: 0, value: 1 } })).toBe("Edited the automation of Bass volume");
    expect(say({ type: "move_marker", marker: 5, beat: 16 })).toBe("Moved marker “Verse” to bar 5");
    expect(say({ type: "add_tempo_change", beat: 4, bpm: 92.5 })).toBe("Tempo → 92.5 BPM at bar 2");
    expect(say({ type: "set_send", track: 1, target: null, level_db: -6, pre_fader: false })).toMatch(/^Bass send to Master → -6/);
  });
  it("says which sample was heard and placed", () => {
    const event = (what: string, detail: object) => describe(entry(1, { action: "event", what, detail } as Partial<ActionEntry>), c);
    expect(event("sample_preview", { sample: "707 Clap" })).toBe("Listened to “707 Clap”");
    expect(event("sample_place", { sample: "707 Clap", at: 4 })).toBe("Placed “707 Clap” at bar 2");
  });
});

suite("edits of an audio clip", () => {
  const say = (c: object) => describeCommand({ clip: 3, ...c } as never, ctx);
  it("says what was set, not what may have been", () => {
    expect(say({ type: "set_audio_clip", gain_db: 6.1, fade_in_beats: null, fade_out_beats: null, offset_seconds: null })).toBe("Gain → +6.1 dB on “Riff”");
    expect(say({ type: "set_audio_clip", fade_in_beats: 1.5 })).toBe("Fade in → 1.5 beats on “Riff”");
    expect(say({ type: "set_audio_clip", fade_out_beats: 0 })).toBe("Fade out → none on “Riff”");
    expect(say({ type: "set_audio_clip", gain_db: 0, fade_in_beats: 1, fade_out_beats: 1 })).toBe("Changed the gain, fade in and fade out of “Riff”");
    expect(say({ type: "set_audio_clip_props", reversed: true })).toBe("Reversed “Riff”");
    expect(say({ type: "set_audio_clip_props", normalize: true, normalize_mode: "peak" })).toBe("Normalised “Riff”");
    expect(say({ type: "set_audio_warp", mode: "beats" })).toBe("Stretch → Beats on “Riff”");
    expect(say({ type: "set_audio_pitch", transpose: 1 })).toBe("Pitched “Riff” by 1 semitone");
  });
  it("keeps a gain and a fade apart in the list", () => {
    const list = rows([entry(1, { command: { type: "set_audio_clip", clip: 3, gain_db: 2 } as never }), entry(2, { command: { type: "set_audio_clip", clip: 3, fade_in_beats: 1 } as never })], ctx, all);
    expect(list).toHaveLength(2);
  });
});

suite("a mixer scene stored without a name", () => {
  it("is called what the studio named it, never by empty quotes", () => {
    const stored = entry(1, { command: { type: "save_mixer_scene", name: null, scene: null } as never, outcome: { created: [30] } });
    const mix = { ...ctx, project: { ...project, scenes: [{ id: 30, name: "Scene 1" }] } as unknown as Project };
    expect(describe(stored, mix)).toBe("Saved mixer scene “Scene 1”");
    expect(describe(stored, ctx)).toBe("Saved a mixer scene");
  });
});

suite("places in a meter other than 4/4", () => {
  it("counts the meter's own beats, as the transport does", () => {
    const song = { project: { ...project, meter_changes: [{ beat: 8, numerator: 7, denominator: 8 }] } as unknown as Project, devices };
    const at = (beat: number) => describeCommand({ type: "add_marker", beat, name: "Chorus", color: null }, song);
    expect(at(1)).toBe("Added marker “Chorus” at bar 1 beat 2");
    expect(at(24)).toBe("Added marker “Chorus” at bar 7 beat 5");
  });
});
