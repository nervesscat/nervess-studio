import { describe, expect, it } from "vitest";
import { fileSafe, isMidiFile } from "./files";

describe("files", () => {
  it("recognises MIDI files", () => {
    expect(isMidiFile({ name: "Song.MID", type: "" } as File)).toBe(true);
    expect(isMidiFile({ name: "x", type: "audio/midi" } as File)).toBe(true);
    expect(isMidiFile({ name: "drums.wav", type: "audio/wav" } as File)).toBe(false);
  });
  it("makes file names safe", () => {
    expect(fileSafe('My: "song"?')).toBe("My song");
    expect(fileSafe("///")).toBe("Untitled");
  });
});
