import { describe, expect, it } from "vitest";
import { fileSafe, isAudioFile, isMidiFile } from "./files";

describe("files", () => {
  it("recognises MIDI files", () => {
    expect(isMidiFile({ name: "Song.MID", type: "" } as File)).toBe(true);
    expect(isMidiFile({ name: "x", type: "audio/midi" } as File)).toBe(true);
    expect(isMidiFile({ name: "drums.wav", type: "audio/wav" } as File)).toBe(false);
    expect(isAudioFile({ name: "drums.WAV", type: "" } as File)).toBe(true);
    expect(isAudioFile({ name: "x", type: "audio/x-wav" } as File)).toBe(true);
    expect(isAudioFile({ name: "song.mp3", type: "audio/mpeg" } as File)).toBe(false);
  });
  it("makes file names safe", () => {
    expect(fileSafe('My: "song"?')).toBe("My song");
    expect(fileSafe("///")).toBe("Untitled");
  });
});
