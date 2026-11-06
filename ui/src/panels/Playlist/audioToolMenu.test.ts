import { describe, expect, it, vi } from "vitest";
import type { Clip } from "../../api/types";
import { isItem, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { audioToolItems } from "./audioToolMenu";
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
    expect(labels(m)).toEqual(["Slice at transients", "Slice to sampler", "Transients to MIDI", "Consolidate", "Bounce to audio"]);
    item(m, "Slice at").run!();
    item(m, "Transients").run!();
    item(m, "Consolidate").run!();
    item(m, "Bounce").run!();
    expect(run.mock.calls).toEqual([
      ["slice_clip", { clip: 1 }],
      ["transients_to_midi", { clip: 1 }],
      ["consolidate_clips", { clips: [1] }],
      ["bounce_selection", { track: 2, from: 4, to: 8 }],
    ]);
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
});
