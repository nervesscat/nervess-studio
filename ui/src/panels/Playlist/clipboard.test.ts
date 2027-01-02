import { describe, expect, it } from "vitest";
import type { Clip, Track } from "../../api/types";
import { pastePlan, pasteTarget, tracksHere } from "./clipboard";

const track = (id: number, kind: Track["kind"]): Track =>
  ({ id, name: `T${id}`, kind, color: "#888", instrument: null, bus: { effects: [], volume_db: 0, pan: 0 }, mute: false, solo: false, armed: false }) as unknown as Track;
const tracks = [track(1, "instrument"), track(2, "instrument"), track(3, "audio")];
const midi: Clip = {
  id: 10,
  track: 1,
  name: "Bass",
  start: 8,
  length: 4,
  content: { type: "midi", notes: [{ id: 50, pitch: 40, start: 0, length: 1, velocity: 0.7 }] },
};
const midi2: Clip = { ...midi, id: 11, start: 12, content: { type: "midi", notes: [] } };
const audio: Clip = {
  id: 20,
  track: 3,
  name: "Loop",
  start: 4,
  length: 8,
  content: { type: "audio", source: "loop.wav", offset_seconds: 0.5, gain_db: -3, fade_in_beats: 1, fade_out_beats: 0 },
};

describe("paste target", () => {
  it("is the selected track when everything came from one other track that fits", () => {
    expect(pasteTarget([midi, midi2], 2, tracks)).toBe(2);
    expect(pasteTarget([midi], 1, tracks)).toBeNull();
    expect(pasteTarget([midi], 3, tracks)).toBeNull();
    expect(pasteTarget([midi, audio], 2, tracks)).toBeNull();
    expect(pasteTarget([midi], null, tracks)).toBeNull();
  });
});

describe("pasting where the copied tracks are not", () => {
  const named = (id: number, name: string, kind: Track["kind"]) => ({ ...track(id, kind), name });
  it("finds the track of the same name that can hold the clips, each once, or asks for a new one", () => {
    const from = [named(1, "Bass", "instrument"), named(3, "Loops", "audio")];
    const there = [named(5, "Keys", "instrument"), named(6, "bass", "instrument"), named(7, "Loops", "instrument")];
    expect([...tracksHere([midi, audio], from, there)]).toEqual([
      [1, 6],
      [3, null],
    ]);
    const twins = [named(1, "Bass", "instrument"), named(2, "Bass", "instrument")];
    expect([...tracksHere([midi, { ...midi2, track: 2 }], twins, there)]).toEqual([
      [1, 6],
      [2, null],
    ]);
  });
});

describe("paste plan", () => {
  it("duplicates clips that still exist unchanged on their own track, keeping their spacing", () => {
    const p = pastePlan([midi, midi2], 32, [midi, midi2], tracks, null);
    expect(p.first).toEqual([
      { type: "duplicate_clip", clip: 10, start: 32 },
      { type: "duplicate_clip", clip: 11, start: 36 },
    ]);
    expect(p.second([100, 101])).toEqual([]);
  });
  it("makes cut clips again from their snapshot: notes and audio settings", () => {
    const p = pastePlan([midi, audio], 16, [], tracks, null);
    expect(p.first).toEqual([
      { type: "add_midi_clip", track: 1, start: 20, length: 4, name: "Bass" },
      { type: "add_audio_clip", track: 3, start: 16, length: 8, source: "loop.wav", name: "Loop" },
    ]);
    expect(p.second([100, 101])).toEqual([
      { type: "set_notes", clip: 100, notes: [{ pitch: 40, start: 0, length: 1, velocity: 0.7 }] },
      { type: "set_audio_clip", clip: 101, offset_seconds: 0.5, gain_db: -3, fade_in_beats: 1, fade_out_beats: 0 },
    ]);
    // A clip that failed to be made gets nothing.
    expect(p.second([undefined, 101])).toHaveLength(1);
  });
  it("carries an audio clip's fade curves, reverse and gain envelope", () => {
    const props = {
      fade_in_curve: "s_curve" as const,
      fade_out_curve: "linear" as const,
      reversed: true,
      reverse_anchor: 3,
      normalize: true,
      normalize_peak_db: -1,
      remove_dc: false,
      gain_envelope: [{ seconds: 0.5, db: -6 }],
    };
    const shaped: Clip = { ...audio, content: { ...(audio.content as Extract<Clip["content"], { type: "audio" }>), props } };
    const p = pastePlan([shaped], 16, [], tracks, null);
    expect(p.second([101]).slice(1)).toEqual([
      { type: "set_audio_clip_props", clip: 101, ...props, gain_envelope: undefined },
      { type: "set_clip_gain_envelope", clip: 101, points: [{ seconds: 0.5, db: -6 }] },
    ]);
  });
  it("pastes onto another track, and as copied when the clip changed since", () => {
    const edited: Clip = { ...midi, content: { type: "midi", notes: [] } };
    expect(pastePlan([midi], 0, [edited], tracks, null).first[0]).toMatchObject({ type: "add_midi_clip", track: 1 });
    expect(pastePlan([midi], 0, [midi], tracks, 2).first[0]).toMatchObject({ type: "add_midi_clip", track: 2, start: 0 });
  });
  it("skips clips whose track is gone or does not fit", () => {
    expect(pastePlan([midi], 0, [], [track(3, "audio")], null).first).toEqual([]);
    expect(pastePlan([audio], 0, [], tracks, 2).first).toEqual([]);
  });
});
