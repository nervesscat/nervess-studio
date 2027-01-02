import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Project } from "../../api/types";
import { useStudio } from "../../store";
import { renameSelected } from "./renameSelected";

const ask = vi.hoisted(() => vi.fn(async (_title: string, _value: string) => "New"));
vi.mock("../../overlays/questions", () => ({ askText: ask }));

describe("F2 in the playlist", () => {
  const run = vi.fn(async () => []);
  beforeEach(() => {
    vi.clearAllMocks();
    const project = { tracks: [{ id: 1, name: "Pad" }, { id: 2, name: "Arp" }], clips: [{ id: 9, track: 1, name: "Verse" }, { id: 10, track: 2, name: "Pattern" }, { id: 11, track: 2, name: "New" }] } as unknown as Project;
    useStudio.setState({ project, run, selectedTrack: null, selectedClip: null, selectedClips: [] } as never);
  });

  it("gives every selected clip the name, in one step", async () => {
    useStudio.setState({ selectedTrack: 1, selectedClip: 9, selectedClips: [9, 10, 11] });
    await renameSelected();
    expect(run).toHaveBeenLastCalledWith({ type: "rename_clip", clip: 9, name: "New" }, { type: "rename_clip", clip: 10, name: "New" });
  });

  it("names the selected clip, and the track when none is selected or another was picked since", async () => {
    await renameSelected();
    expect(ask).not.toHaveBeenCalled();
    useStudio.setState({ selectedTrack: 1, selectedClip: 9 });
    await renameSelected();
    expect(run).toHaveBeenLastCalledWith({ type: "rename_clip", clip: 9, name: "New" });
    useStudio.setState({ selectedTrack: 2 });
    await renameSelected();
    expect(run).toHaveBeenLastCalledWith({ type: "rename_track", track: 2, name: "New" });
    useStudio.setState({ selectedTrack: 1, selectedClip: null });
    await renameSelected();
    expect(run).toHaveBeenLastCalledWith({ type: "rename_track", track: 1, name: "New" });
  });
});
