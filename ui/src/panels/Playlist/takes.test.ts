import { describe, expect, it, vi } from "vitest";
import type { Clip } from "../../api/types";
import { useStudio } from "../../store";
import { takeBadge } from "./draw";
import { laneMenu, recordedClips, takeMenu, toggleSelectedLanes } from "./takes";

const content = { type: "midi" as const, notes: [] };
const clip: Clip = {
  id: 7,
  track: 1,
  name: "Riff",
  start: 0,
  length: 4,
  content,
  takes: [
    { id: 20, name: "Take 1", content },
    { id: 21, name: "Take 2", content },
  ],
  active_take: 21,
};

describe("takes", () => {
  it("badges clips with more than one take", () => {
    expect(takeBadge(clip)).toBe("2/2");
    expect(takeBadge({ ...clip, takes: clip.takes!.slice(0, 1) })).toBeNull();
    expect(takeBadge({ takes: undefined })).toBeNull();
  });

  it("selects and deletes takes with select_take / remove_take", () => {
    const run = vi.fn(async () => []);
    useStudio.setState({ run });
    const items = takeMenu(clip, 1, () => {});
    const pick = (label: string) => items.find((i) => typeof i === "object" && "label" in i && i.label.startsWith(label)) as { run: () => void; checked?: boolean };
    expect(pick("Take 2").checked).toBe(true);
    pick("Take 1").run();
    pick("Delete take").run();
    expect(run.mock.calls).toEqual([[{ type: "select_take", clip: 7, take: 20 }], [{ type: "remove_take", clip: 7, take: 21 }]]);
  });

  it("drops the other takes, and deletes the take whose lane was clicked", () => {
    const run = vi.fn(async () => []);
    useStudio.setState({ run });
    const pick = (items: ReturnType<typeof takeMenu>, label: string) => items.find((i) => typeof i === "object" && "label" in i && i.label.startsWith(label)) as { run: () => void };
    pick(takeMenu(clip, 1, () => {}), "Keep only").run();
    pick(laneMenu(clip, clip.takes![0]), "Delete take").run();
    expect(run.mock.calls).toEqual([[{ type: "flatten_takes", clip: 7 }], [{ type: "remove_take", clip: 7, take: 20 }]]);
  });

  it("knows what a recording made: new clips, and clips with a new take", () => {
    const other = { ...clip, id: 8, takes: undefined };
    expect(recordedClips(new Map([[7, 2], [8, 0]]), [clip, other])).toEqual([]);
    expect(recordedClips(new Map([[7, 1], [8, 0]]), [clip, other])).toEqual([clip]);
    expect(recordedClips(new Map([[7, 2]]), [clip, other])).toEqual([other]);
  });

  it("shows and hides the take lanes", () => {
    const toggle = vi.fn();
    const items = takeMenu(clip, 1, () => {}, { shown: false, toggle });
    const item = items.find((i) => typeof i === "object" && "label" in i && i.label === "Show take lanes") as { run: () => void };
    item.run();
    expect(toggle).toHaveBeenCalled();
    expect(takeMenu(clip, 1, () => {}).some((i) => typeof i === "object" && "label" in i && i.label.includes("take lanes"))).toBe(false);
  });
});

describe("toggleSelectedLanes", () => {
  const clip = (id: number, takes: number): Clip =>
    ({
      id,
      track: 1,
      name: "c",
      start: 0,
      length: 4,
      content: { type: "midi", notes: [] },
      takes: Array.from({ length: takes }, (_, i) => ({ id: 100 + id * 10 + i, name: `Take ${i + 1}`, content: { type: "midi", notes: [] } })),
    }) as Clip;
  const clips = [clip(1, 2), clip(2, 3), clip(3, 0)];
  it("opens the selected clips with takes, then closes them, leaving others alone", () => {
    expect(toggleSelectedLanes([], clips, [1, 3])).toEqual([1]);
    expect(toggleSelectedLanes([1], clips, [1, 2])).toEqual([1, 2]);
    expect(toggleSelectedLanes([1, 2, 9], clips, [1, 2])).toEqual([9]);
    expect(toggleSelectedLanes([9], clips, [3])).toEqual([9]);
  });
});
