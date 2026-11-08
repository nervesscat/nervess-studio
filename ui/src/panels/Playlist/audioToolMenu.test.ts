import { describe, expect, it, vi } from "vitest";
import type { Clip } from "../../api/types";
import { isItem, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { audioToolItems, crossfadePair, msToBeats } from "./audioToolMenu";
import { clipMenu } from "./menus";

const audio = (id: number, track: number, start: number, length: number): Clip =>
  ({ id, track, name: `a${id}`, start, length, content: { type: "audio", source: "x.wav", offset_seconds: 0, gain_db: 0, fade_in_beats: 0, fade_out_beats: 0 } }) as Clip;
const midi = (id: number, track: number, start: number, length: number): Clip => ({ id, track, name: `m${id}`, start, length, content: { type: "midi", notes: [] } });
const labels = (m: MenuEntry[]) => m.filter(isItem).map((i) => i.label);
const item = (m: MenuEntry[], label: string) => m.filter(isItem).find((i) => i.label.startsWith(label)) as MenuItem;

describe("audioToolItems", () => {
  it("slices, extracts and consolidates an audio clip", () => {
    const run = vi.fn();
    const c = audio(1, 2, 4, 4);
    const m = audioToolItems(c, [c], run);
    expect(labels(m)).toEqual(["Slice at transients", "Slice to sampler", "Transients to MIDI", "Strip silence", "Level clip gain", "Fade selected", "Normalize clip gain", "Consolidate", "Bounce to audio"]);
    item(m, "Slice at").run!();
    item(m, "Transients").run!();
    item(m, "Strip silence").run!();
    item(m, "Level clip gain").run!();
    item(m, "Consolidate").run!();
    item(m, "Bounce").run!();
    expect(run.mock.calls).toEqual([
      ["slice_clip", { clip: 1 }],
      ["transients_to_midi", { clip: 1 }],
      ["strip_silence", { clip: 1 }],
      ["level_clip", { clip: 1 }],
      ["consolidate_clips", { clips: [1] }],
      ["bounce_selection", { track: 2, from: 4, to: 8 }],
    ]);
  });
  it("normalizes the selected audio clips each, or together when there are several", () => {
    const run = vi.fn();
    const a = audio(1, 2, 0, 4);
    const b = audio(3, 2, 4, 4);
    const one = audioToolItems(a, [a], run);
    const sub = (m: MenuEntry[], label: string) => (item(m, label) as unknown as { items: { label: string; run: () => void }[] }).items;
    expect(sub(one, "Normalize clip gain").map((i) => i.label)).toEqual(["Peak to -1 dB", "Loudness to -18 LUFS"]);
    const two = sub(audioToolItems(a, [a, b], run), "Normalize 2 selected");
    two[2].run();
    expect(run.mock.calls).toEqual([["normalize_clips", { clips: [1, 3], measure: "peak", target_db: -1, together: true }]]);
  });
  it("consolidates only audio on one track, and bounces the clicked clip's track's span", () => {
    const run = vi.fn();
    const a = audio(1, 2, 0, 2);
    const b = audio(2, 2, 6, 2);
    const other = audio(3, 5, 0, 16);
    expect(item(audioToolItems(a, [a, b], run), "Consolidate").label).toBe("Consolidate 2 clips");
    const m = audioToolItems(a, [a, b, other], run);
    expect(labels(m).some((l) => l.startsWith("Consolidate"))).toBe(false);
    item(m, "Bounce").run!();
    expect(run).toHaveBeenLastCalledWith("bounce_selection", { track: 2, from: 0, to: 8 });
  });
  it("offers only a bounce for MIDI clips, and the clip menu carries the items when given a runner", () => {
    const c = midi(4, 1, 0, 4);
    expect(labels(audioToolItems(c, [c], vi.fn()))).toEqual(["Bounce to audio"]);
    const deps = { run: vi.fn(), open: vi.fn(), ask: vi.fn(), split: vi.fn(), copy: vi.fn(), cut: vi.fn() };
    expect(labels(clipMenu(c, [c], 0, 4, deps))).not.toContain("Bounce to audio");
    expect(labels(clipMenu(c, [c], 0, 4, { ...deps, audioTool: vi.fn() }))).toContain("Bounce to audio");
  });
  it("crossfades two touching or overlapping audio clips on one track, left and right by start", () => {
    const run = vi.fn();
    const a = audio(1, 2, 0, 4);
    const b = audio(2, 2, 4, 4);
    item(audioToolItems(b, [b, a], run), "Crossfade").run!();
    expect(run).toHaveBeenLastCalledWith("crossfade_clips", { clips: [1, 2] });
    expect(crossfadePair([a, audio(3, 2, 3, 4)])?.map((c) => c.id)).toEqual([1, 3]);
    expect(crossfadePair([a, audio(4, 2, 5, 2)])).toBeNull();
    expect(crossfadePair([a, audio(5, 3, 4, 2)])).toBeNull();
    expect(crossfadePair([a, midi(6, 2, 4, 2)])).toBeNull();
    expect(crossfadePair([a])).toBeNull();
    expect(labels(audioToolItems(a, [a], run))).not.toContain("Crossfade");
  });
  it("fades the selected audio clips, with short fades in milliseconds at the tempo", () => {
    const run = vi.fn();
    const a = audio(1, 2, 0, 4);
    const b = audio(2, 3, 8, 4);
    const m = audioToolItems(a, [a, b, midi(3, 2, 4, 4)], run, 150);
    const sub = item(m, "Fade 2 selected").items!;
    expect(labels(sub)).toEqual(["Short fades (10 ms)", "Fade in 1 beat", "Fade out 1 beat", "Remove fades"]);
    for (const l of labels(sub)) item(sub, l).run!();
    expect(msToBeats(10, 150)).toBeCloseTo(0.025);
    expect(run.mock.calls).toEqual([
      ["fade_clips", { clips: [1, 2], fade_in: msToBeats(10, 150), fade_out: msToBeats(10, 150) }],
      ["fade_clips", { clips: [1, 2], fade_in: 1 }],
      ["fade_clips", { clips: [1, 2], fade_out: 1 }],
      ["fade_clips", { clips: [1, 2], fade_in: 0, fade_out: 0 }],
    ]);
    const c = midi(4, 1, 0, 4);
    expect(labels(audioToolItems(c, [c], run)).some((l) => l.startsWith("Fade"))).toBe(false);
  });
});
