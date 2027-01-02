import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Project } from "../../api/types";
import { api } from "../../api/client";
import { OTHER, useAsk } from "../../overlays/questions";
import { useStudio } from "../../store";
import { leaveSong } from "./actions";

const song = (path: string | null, dirty: boolean) => useStudio.setState({ dialog: null, project: { name: "Neon", tracks: [], clips: [], file: { path, dirty } } as unknown as Project });
const asked = () => useAsk.getState().question;

describe("leaving a song", () => {
  const save = vi.spyOn(api.files, "save").mockResolvedValue({} as never);
  beforeEach(() => {
    save.mockClear();
    useAsk.setState({ question: null });
  });

  it("asks nothing when it is saved", async () => {
    song("/a.nervess", false);
    expect(await leaveSong()).toBe(true);
    expect(asked()).toBeNull();
  });

  it("saves it, leaves it as it is, or stays", async () => {
    song("/a.nervess", true);
    for (const [answer, leaves, saves] of [["", true, 1], [OTHER, true, 1], [null, false, 1]] as const) {
      const left = leaveSong();
      asked()!.answer(answer);
      expect(await left).toBe(leaves);
      expect(save).toHaveBeenCalledTimes(saves);
    }
  });

  it("stays when the save fails, and asks for a place when it has no file", async () => {
    song("/a.nervess", true);
    save.mockRejectedValueOnce(new Error("The disk is full"));
    let left = leaveSong();
    asked()!.answer("");
    expect(await left).toBe(false);
    song(null, true);
    left = leaveSong();
    asked()!.answer("");
    expect(await left).toBe(false);
    expect(useStudio.getState().dialog).toBe("saveAs");
  });
});
