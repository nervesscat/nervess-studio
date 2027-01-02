import { describe, expect, it } from "vitest";
import type { Project } from "../api/types";
import { recordHelp } from "./recordHelp";

const song = (...tracks: [number, string, boolean][]) =>
  ({ tracks: tracks.map(([id, kind, armed]) => ({ id, kind, armed, name: `T${id}` })) }) as unknown as Project;
const none = { audio_input: null };

describe("what keeps the record button from recording", () => {
  it("offers to arm the selected track, or the only one", () => {
    expect(recordHelp(song([1, "instrument", false], [2, "audio", false]), 2, none)?.fix).toEqual({ arm: 2 });
    expect(recordHelp(song([1, "instrument", false]), null, none)?.label).toBe("Arm T1 and record");
    // Which one is meant is not known: the studio's own message says to arm one.
    expect(recordHelp(song([1, "instrument", false], [2, "audio", false]), null, none)).toBeNull();
  });
  it("offers the inputs when only audio tracks are armed and none is chosen", () => {
    expect(recordHelp(song([1, "audio", true]), 1, none)?.fix).toEqual({ input: true });
    expect(recordHelp(song([1, "audio", true], [2, "instrument", true]), 1, none)).toBeNull();
  });
});
