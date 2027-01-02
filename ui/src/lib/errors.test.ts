import { afterEach, describe, expect, it, vi } from "vitest";
import { OFFLINE, plainError, request } from "./errors";

afterEach(() => vi.unstubAllGlobals());

describe("errors in words", () => {
  it("says that a thing is gone, without its number", () => {
    expect(plainError("no track 1760")).toBe("That track is not in the song any more.");
    expect(plainError("no automation lane 3")).toBe("That automation lane is not in the song any more.");
    expect(plainError("invalid: no VCA 12")).toBe("That VCA is not in the song any more.");
    expect(plainError("invalid: clip 4 has no take 2")).toBe("That take is not in the song any more.");
    expect(plainError("invalid: tempo 9999 outside 20..999")).toBe("Tempo 9999 outside 20 to 999");
    expect(plainError("invalid: pitch 200 > 127")).toBe("Pitch 200 is over 127");
    expect(plainError("invalid: beat must be >= 0")).toBe("Beat must be 0 or more");
    expect(plainError("no presets 2 tags")).toBe("No presets 2 tags");
  });
  it("names the file, not the system's error", () => {
    expect(plainError("/home/me/songs/nope.nervess: No such file or directory (os error 2)")).toBe("There is no file or folder “nope.nervess”.");
    expect(plainError("/root/x: Permission denied (os error 13)")).toBe("You have no permission to use “x” here. Pick another folder.");
    expect(plainError("midi file: invalid midi: not a midi file")).toBe("The file is not a MIDI file the studio can read.");
    expect(plainError("track 3 has no instrument")).toBe("Track 3 has no instrument");
    expect(plainError("fx.nope is not an effect")).toBe("fx.nope is not an effect");
  });

  it("says the studio is not answering when a request never arrives, and keeps an abort", async () => {
    vi.stubGlobal("fetch", () => Promise.reject(new TypeError("Failed to fetch")));
    await expect(request("/api/project")).rejects.toThrow(OFFLINE);
    const abort = new DOMException("stop", "AbortError");
    vi.stubGlobal("fetch", () => Promise.reject(abort));
    await expect(request("/api/project")).rejects.toBe(abort);
  });
});
