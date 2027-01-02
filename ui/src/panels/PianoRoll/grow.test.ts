import { describe, expect, it } from "vitest";
import type { Clip } from "../../api/types";
import { grownLength, nextClipStart } from "./grow";

describe("notes past the clip's end", () => {
  it("grow the clip to the bar line after them, and leave it for one that only rings past", () => {
    expect(grownLength([{ start: 4, length: 1 }, { start: 7, length: 0.5 }], 4, 4)).toBe(8);
    expect(grownLength([{ start: 3, length: 4 }], 4, 4)).toBe(4);
    expect(grownLength([{ start: 1, length: 1 }], 4, 4)).toBe(4);
    expect(grownLength([{ start: 3.5, length: 0.5 }], 3.5, 3.5)).toBe(7);
  });
  it("know where the next clip of the track starts", () => {
    const c = (id: number, track: number, start: number) => ({ id, track, start }) as Clip;
    const clips = [c(1, 1, 0), c(2, 1, 8), c(3, 2, 4), c(4, 1, 16)];
    expect(nextClipStart(clips, clips[0])).toBe(8);
    expect(nextClipStart(clips, clips[3])).toBe(Infinity);
  });
});
