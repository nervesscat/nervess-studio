import { describe, expect, it, vi } from "vitest";
import type { Clip } from "../../api/types";
import { useStudio } from "../../store";
import { takeBadge } from "./draw";
import { takeMenu } from "./takes";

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

  it("shows and hides the take lanes", () => {
    const toggle = vi.fn();
    const items = takeMenu(clip, 1, () => {}, { shown: false, toggle });
    const item = items.find((i) => typeof i === "object" && "label" in i && i.label === "Show take lanes") as { run: () => void };
    item.run();
    expect(toggle).toHaveBeenCalled();
    expect(takeMenu(clip, 1, () => {}).some((i) => typeof i === "object" && "label" in i && i.label.includes("take lanes"))).toBe(false);
  });
});
