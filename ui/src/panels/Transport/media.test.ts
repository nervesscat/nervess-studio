import { describe, expect, it } from "vitest";
import type { MediaFile } from "../../api/types";
import { parseFolders, size, sortPool, splitPath } from "./media";

const f = (source: string, exists: boolean): MediaFile => ({ source, path: source, exists, bytes: null, uses: 1, tracks: [] });

describe("audio files", () => {
  it("formats sizes", () => {
    expect(size(null)).toBe("");
    expect(size(512)).toBe("512 B");
    expect(size(1536)).toBe("1.5 KB");
    expect(size(30 * 1024 * 1024)).toBe("30 MB");
  });

  it("lists missing files first", () => {
    expect(sortPool([f("b.wav", true), f("c.wav", false), f("a.wav", true)]).map((x) => x.source)).toEqual(["c.wav", "a.wav", "b.wav"]);
  });

  it("reads typed folders", () => {
    expect(parseFolders(" /a \n\n/b;/c ")).toEqual(["/a", "/b", "/c"]);
  });
});

describe("splitPath", () => {
  it("parts a file's name from its folder, on any system", () => {
    expect(splitPath("samples/drums/kick.wav")).toEqual({ name: "kick.wav", folder: "samples/drums" });
    expect(splitPath("C:\\music\\kick.wav")).toEqual({ name: "kick.wav", folder: "C:\\music" });
    expect(splitPath("kick.wav")).toEqual({ name: "kick.wav", folder: "" });
  });
});
