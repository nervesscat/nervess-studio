import { describe, expect, it } from "vitest";
import type { Clip } from "../../api/types";
import { savedViewKey } from "./viewMemory";

const clip = { id: 1, start: 0, length: 4 } as Clip;

describe("view memory key", () => {
  it("tells apart the same clip id in two projects", () => {
    expect(savedViewKey("Song A", clip)).not.toBe(savedViewKey("Song B", clip));
  });

  it("is stable for the same clip, and changes when its span changes", () => {
    expect(savedViewKey("Song", clip)).toBe(savedViewKey("Song", { ...clip }));
    expect(savedViewKey("Song", clip)).not.toBe(savedViewKey("Song", { ...clip, length: 8 }));
  });
});
